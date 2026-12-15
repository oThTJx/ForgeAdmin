use super::*;
use crate::policy::{resolve_tier_rate, rule_tier_value, tier_amount, RateResolution};
use forge_module_distribution_api::{
    line_source_id, AccrualLine, CatalogSubjectKind, CommissionKind, CommissionMode,
    DistributionCatalogRule, LevelRules, RefundLine, RegionLevel, SettledOrder,
};

fn find_catalog<'a>(
    rows: &'a [DistributionCatalogRule],
    source_module: &str,
    subject_kind: CatalogSubjectKind,
    subject_id: &str,
    level_id: Option<&str>,
) -> Option<&'a DistributionCatalogRule> {
    rows.iter().find(|row| {
        row.source_module == source_module
            && row.subject_kind == subject_kind
            && row.subject_id == subject_id
            && row.level_id.as_deref() == level_id
    })
}

async fn load_levels_tx(
    tx: &mut Transaction<'_, Postgres>,
    tenant_id: &str,
) -> Result<Vec<DistributionLevel>, ApiError> {
    let rows = sqlx::query("SELECT * FROM distribution_level WHERE tenant_id=$1 ORDER BY rank")
        .bind(tenant_id)
        .fetch_all(&mut **tx)
        .await
        .map_err(map_err)?;
    Ok(rows.iter().map(level_from).collect())
}

async fn load_member_tx(
    tx: &mut Transaction<'_, Postgres>,
    tenant_id: &str,
    member_id: &str,
) -> Result<Option<Distributor>, ApiError> {
    let row =
        sqlx::query("SELECT * FROM distribution_member WHERE tenant_id=$1 AND member_id=$2")
            .bind(tenant_id)
            .bind(member_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(map_err)?;
    Ok(row.as_ref().map(distributor_from))
}

async fn load_catalog_tx(
    tx: &mut Transaction<'_, Postgres>,
    tenant_id: &str,
    source_module: &str,
) -> Result<Vec<DistributionCatalogRule>, ApiError> {
    let rows = sqlx::query(
        "SELECT * FROM distribution_catalog_rule
         WHERE tenant_id=$1 AND source_module=$2",
    )
    .bind(tenant_id)
    .bind(source_module)
    .fetch_all(&mut **tx)
    .await
    .map_err(map_err)?;
    Ok(rows.iter().map(catalog_from).collect())
}

#[allow(clippy::too_many_arguments)]
async fn insert_commission_tx(
    tx: &mut Transaction<'_, Postgres>,
    tenant_id: &str,
    source_module: &str,
    buyer_id: &str,
    receiver_id: &str,
    kind: CommissionKind,
    tier: u8,
    source_id: &str,
    mode: CommissionMode,
    value: i64,
    base_cents: i64,
    quantity: i64,
    region_level: Option<&str>,
    level_id: Option<&str>,
    product_id: Option<&str>,
    sku_id: Option<&str>,
    frozen_days: i64,
) -> Result<Option<CommissionRecord>, ApiError> {
    let amount = tier_amount(mode, value, base_cents, quantity);
    if amount <= 0 {
        return Ok(None);
    }
    let now = now_ms();
    let frozen = frozen_days > 0;
    let available_at = if frozen {
        now.saturating_add(frozen_days.max(0) * 86_400_000)
    } else {
        now
    };
    let bps = if mode == CommissionMode::Percent {
        value as i32
    } else {
        0
    };
    let row = sqlx::query(
        "INSERT INTO distribution_commission
         (id,tenant_id,source_module,source_id,buyer_id,receiver_id,kind,tier,level_id,commission_mode,region_level,quantity,base_cents,bps,amount_cents,reversed_cents,status,product_id,sku_id,available_at_unix_ms,created_at_unix_ms,updated_at_unix_ms)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,0,$16,$17,$18,$19,$20,$20)
         ON CONFLICT (tenant_id, source_module, source_id, receiver_id, kind, tier, region_level) DO NOTHING
         RETURNING *",
    )
    .bind(id("com"))
    .bind(tenant_id)
    .bind(source_module)
    .bind(source_id)
    .bind(buyer_id)
    .bind(receiver_id)
    .bind(kind.as_str())
    .bind(tier as i32)
    .bind(level_id)
    .bind(mode.as_str())
    .bind(region_level)
    .bind(quantity)
    .bind(base_cents)
    .bind(bps)
    .bind(amount)
    .bind(if frozen { "frozen" } else { "available" })
    .bind(product_id)
    .bind(sku_id)
    .bind(available_at)
    .bind(now)
    .fetch_optional(&mut **tx)
    .await
    .map_err(map_err)?;
    let Some(row) = row else {
        return Ok(None);
    };
    ensure_account_tx(tx, tenant_id, receiver_id).await?;
    if frozen {
        sqlx::query(
            "UPDATE distribution_account
             SET frozen_cents=frozen_cents+$3, version=version+1, updated_at_unix_ms=$4
             WHERE tenant_id=$1 AND member_id=$2",
        )
        .bind(tenant_id)
        .bind(receiver_id)
        .bind(amount)
        .bind(now)
        .execute(&mut **tx)
        .await
        .map_err(map_err)?;
    } else {
        sqlx::query(
            "UPDATE distribution_account
             SET available_cents=available_cents+$3, version=version+1, updated_at_unix_ms=$4
             WHERE tenant_id=$1 AND member_id=$2",
        )
        .bind(tenant_id)
        .bind(receiver_id)
        .bind(amount)
        .bind(now)
        .execute(&mut **tx)
        .await
        .map_err(map_err)?;
    }
    sqlx::query(
        "INSERT INTO distribution_ledger
         (id,tenant_id,member_id,kind,amount_cents,commission_id,withdrawal_id,note,created_at_unix_ms)
         VALUES ($1,$2,$3,$4,$5,$6,NULL,$7,$8)",
    )
    .bind(id("dled"))
    .bind(tenant_id)
    .bind(receiver_id)
    .bind(if frozen {
        "commission_frozen"
    } else {
        "commission_available"
    })
    .bind(amount)
    .bind(row.get::<String, _>("id"))
    .bind(format!("{source_module}:{source_id} {kind:?} {tier}"))
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(map_err)?;
    Ok(Some(commission_from(&row)))
}

#[async_trait]
impl CommissionAccrual for PgMemberDistribution {
    async fn accrue_settled(
        &self,
        tenant_id: &str,
        source_module: &str,
        order: &SettledOrder<'_>,
    ) -> Result<Vec<CommissionRecord>, ApiError> {
        let rule = self.rule(tenant_id).await?;
        if !rule.enabled {
            return Ok(Vec::new());
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let levels = load_levels_tx(&mut tx, tenant_id).await?;
        let buyer = load_member_tx(&mut tx, tenant_id, order.buyer_id).await?;
        let mut receivers: Vec<(u8, Distributor)> = Vec::new();
        if let Some(first) = match buyer.as_ref().and_then(|buyer| buyer.inviter_id.as_deref()) {
            Some(id) => load_member_tx(&mut tx, tenant_id, id).await?,
            None => None,
        } {
            receivers.push((1, first.clone()));
            if let Some(second_id) = first.inviter_id.as_deref() {
                if let Some(second) = load_member_tx(&mut tx, tenant_id, second_id).await? {
                    receivers.push((2, second));
                }
            }
        }
        receivers.retain(|(_, row)| row.status == "active");
        let catalog = load_catalog_tx(&mut tx, tenant_id, source_module).await?;
        let region_agents = super::pg_regions::load_region_agents_tx(&mut tx, tenant_id).await?;
        let units: Vec<(Option<AccrualLine>, i64, i64, String)> = if order.lines.is_empty() {
            vec![(None, order.paid_cents, 1, order.order_id.to_string())]
        } else {
            order
                .lines
                .iter()
                .map(|line| {
                    (
                        Some(line.clone()),
                        line.line_paid_cents,
                        line.quantity.max(1),
                        line_source_id(order.order_id, &line.sku_id),
                    )
                })
                .collect()
        };
        let mut created = Vec::new();
        for (line, base_cents, quantity, source_id) in &units {
            for (tier, receiver) in &receivers {
                let level = crate::policy::level_for_member(&levels, receiver);
                let level_id = level.map(|row| row.id.as_str());
                let layers: Vec<Option<&DistributionCatalogRule>> = match line {
                    Some(line) => vec![
                        find_catalog(
                            &catalog,
                            source_module,
                            CatalogSubjectKind::Sku,
                            &line.sku_id,
                            level_id,
                        ),
                        find_catalog(
                            &catalog,
                            source_module,
                            CatalogSubjectKind::Sku,
                            &line.sku_id,
                            None,
                        ),
                        find_catalog(
                            &catalog,
                            source_module,
                            CatalogSubjectKind::Product,
                            &line.product_id,
                            level_id,
                        ),
                        find_catalog(
                            &catalog,
                            source_module,
                            CatalogSubjectKind::Product,
                            &line.product_id,
                            None,
                        ),
                    ],
                    None => vec![None, None, None, None],
                };
                let tenant_rate = rule_tier_value(&rule, *tier);
                let resolved =
                    resolve_tier_rate(rule.commission_mode, tenant_rate, level, *tier, &layers);
                let (mode, raw_value) = match resolved {
                    RateResolution::Skip => continue,
                    RateResolution::Rate { mode, value } => (mode, value),
                };
                let value = match mode {
                    CommissionMode::Percent => {
                        self.effective_bps(*base_cents, raw_value as i32) as i64
                    }
                    CommissionMode::Fixed => raw_value,
                };
                if let Some(row) = insert_commission_tx(
                    &mut tx,
                    tenant_id,
                    source_module,
                    order.buyer_id,
                    &receiver.member_id,
                    CommissionKind::Order,
                    *tier,
                    source_id,
                    mode,
                    value,
                    *base_cents,
                    *quantity,
                    None,
                    level_id,
                    line.as_ref().map(|line| line.product_id.as_str()),
                    line.as_ref().map(|line| line.sku_id.as_str()),
                    rule.frozen_days,
                )
                .await?
                {
                    created.push(row);
                }
            }
        }
        if let Some(buyer) = buyer
            .as_ref()
            .filter(|buyer| rule.self_purchase_enabled && buyer.status == "active")
        {
            let level = crate::policy::level_for_member(&levels, buyer);
            let raw = crate::policy::self_rate(&rule, level);
            for (line, base_cents, quantity, source_id) in &units {
                let value = match rule.commission_mode {
                    CommissionMode::Percent => {
                        self.effective_bps(*base_cents, raw as i32) as i64
                    }
                    CommissionMode::Fixed => raw,
                };
                if let Some(row) = insert_commission_tx(
                    &mut tx,
                    tenant_id,
                    source_module,
                    order.buyer_id,
                    &buyer.member_id,
                    CommissionKind::SelfPurchase,
                    0,
                    source_id,
                    rule.commission_mode,
                    value,
                    *base_cents,
                    *quantity,
                    None,
                    level.map(|row| row.id.as_str()),
                    line.as_ref().map(|line| line.product_id.as_str()),
                    line.as_ref().map(|line| line.sku_id.as_str()),
                    rule.frozen_days,
                )
                .await?
                {
                    created.push(row);
                }
            }
        }
        if let Some(region) = order.region {
            for (region_level, code) in [
                (RegionLevel::District, region.district_code.as_deref()),
                (RegionLevel::City, region.city_code.as_deref()),
                (RegionLevel::Province, region.province_code.as_deref()),
            ] {
                let Some(code) = code else { continue };
                let Some(agent) =
                    super::pg_regions::find_region_agent(&region_agents, region_level, code)
                else {
                    continue;
                };
                let (mode, raw) = crate::policy::region_rate(&rule, agent);
                let value = match mode {
                    CommissionMode::Percent => {
                        self.effective_bps(order.paid_cents, raw as i32) as i64
                    }
                    CommissionMode::Fixed => raw,
                };
                if let Some(row) = insert_commission_tx(
                    &mut tx,
                    tenant_id,
                    source_module,
                    order.buyer_id,
                    &agent.member_id,
                    CommissionKind::Region,
                    0,
                    order.order_id,
                    mode,
                    value,
                    order.paid_cents,
                    1,
                    Some(region_level.as_str()),
                    None,
                    None,
                    None,
                    rule.frozen_days,
                )
                .await?
                {
                    created.push(row);
                }
            }
        }
        tx.commit().await.map_err(map_err)?;
        let mut evaluate: Vec<String> =
            receivers.iter().map(|(_, row)| row.member_id.clone()).collect();
        if rule.self_purchase_enabled {
            if let Some(buyer) = buyer.as_ref() {
                evaluate.push(buyer.member_id.clone());
            }
        }
        evaluate.sort();
        evaluate.dedup();
        for id in evaluate {
            match self.evaluate_member(tenant_id, &id).await {
                Ok(_) | Err(ApiError::NotFound) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(created)
    }

    async fn reverse_order(
        &self,
        tenant_id: &str,
        source_module: &str,
        order_id: &str,
        refund_cents: i64,
        lines: &[RefundLine],
    ) -> Result<usize, ApiError> {
        if refund_cents <= 0 {
            return Ok(0);
        }
        let prefix = format!("{order_id}#%");
        let line_refunds: std::collections::BTreeMap<String, i64> = lines
            .iter()
            .map(|line| (line_source_id(order_id, &line.sku_id), line.refund_cents))
            .collect();
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let rows = sqlx::query(
            "SELECT * FROM distribution_commission
             WHERE tenant_id=$1 AND source_module=$2
               AND kind <> 'invite'
               AND status <> 'cancelled'
               AND (source_id=$3 OR source_id LIKE $4)
             ORDER BY created_at_unix_ms
             FOR UPDATE",
        )
        .bind(tenant_id)
        .bind(source_module)
        .bind(order_id)
        .bind(&prefix)
        .fetch_all(&mut *tx)
        .await
        .map_err(map_err)?;
        let total_base: i64 = {
            let mut bases: std::collections::BTreeMap<String, i64> =
                std::collections::BTreeMap::new();
            for row in &rows {
                let source_id: String = row.get("source_id");
                let base = row.get::<i64, _>("base_cents").max(0);
                bases
                    .entry(source_id)
                    .and_modify(|value| *value = (*value).max(base))
                    .or_insert(base);
            }
            bases.values().sum()
        };
        if total_base <= 0 {
            return Ok(0);
        }
        let now = now_ms();
        let mut adjusted = 0;
        for row in rows {
            let mut commission = commission_from(&row);
            if commission.base_cents <= 0 {
                continue;
            }
            let remaining = commission.amount_cents - commission.reversed_cents;
            if remaining <= 0 {
                continue;
            }
            let reverse = if line_refunds.is_empty() {
                (commission.amount_cents.saturating_mul(refund_cents) / total_base).min(remaining)
            } else {
                let refund = if commission.kind == CommissionKind::Region {
                    refund_cents
                } else {
                    line_refunds
                        .get(&commission.source_id)
                        .copied()
                        .unwrap_or(0)
                };
                if refund <= 0 {
                    continue;
                }
                (commission.amount_cents.saturating_mul(refund) / commission.base_cents)
                    .min(remaining)
            };
            if reverse <= 0 {
                continue;
            }
            let was_frozen = commission.status == "frozen";
            commission.reversed_cents += reverse;
            if commission.reversed_cents >= commission.amount_cents {
                commission.status = "cancelled".into();
            }
            sqlx::query(
                "UPDATE distribution_commission
                 SET reversed_cents=$2, status=$3, updated_at_unix_ms=$4
                 WHERE id=$1",
            )
            .bind(&commission.id)
            .bind(commission.reversed_cents)
            .bind(&commission.status)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
            if was_frozen {
                sqlx::query(
                    "UPDATE distribution_account
                     SET frozen_cents=frozen_cents-$3, version=version+1, updated_at_unix_ms=$4
                     WHERE tenant_id=$1 AND member_id=$2",
                )
                .bind(tenant_id)
                .bind(&commission.receiver_id)
                .bind(reverse)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(map_err)?;
            } else {
                sqlx::query(
                    "UPDATE distribution_account
                     SET available_cents=available_cents-$3, version=version+1, updated_at_unix_ms=$4
                     WHERE tenant_id=$1 AND member_id=$2",
                )
                .bind(tenant_id)
                .bind(&commission.receiver_id)
                .bind(reverse)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(map_err)?;
            }
            sqlx::query(
                "INSERT INTO distribution_ledger
                 (id,tenant_id,member_id,kind,amount_cents,commission_id,withdrawal_id,note,created_at_unix_ms)
                 VALUES ($1,$2,$3,'commission_refund',$4,$5,NULL,$6,$7)",
            )
            .bind(id("dled"))
            .bind(tenant_id)
            .bind(&commission.receiver_id)
            .bind(-reverse)
            .bind(&commission.id)
            .bind(format!("refund {source_module}:{}", commission.source_id))
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
            adjusted += 1;
        }
        tx.commit().await.map_err(map_err)?;
        Ok(adjusted)
    }
}
