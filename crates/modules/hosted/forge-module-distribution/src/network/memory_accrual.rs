use super::*;
use crate::policy::{resolve_tier_rate, rule_tier_value, tier_amount, RateResolution};
use forge_module_distribution_api::{
    line_source_id, AccrualLine, CatalogSubjectKind, CommissionKind, CommissionMode,
    CommissionRecord, DistributionCatalogRule, LevelRules, RefundLine, RegionLevel, SettledOrder,
};

fn find_catalog<'a>(
    catalog: &'a [DistributionCatalogRule],
    tenant_id: &str,
    source_module: &str,
    subject_kind: CatalogSubjectKind,
    subject_id: &str,
    level_id: Option<&str>,
) -> Option<&'a DistributionCatalogRule> {
    catalog.iter().find(|row| {
        row.tenant_id == tenant_id
            && row.source_module == source_module
            && row.subject_kind == subject_kind
            && row.subject_id == subject_id
            && row.level_id.as_deref() == level_id
    })
}

#[async_trait]
impl CommissionAccrual for MemoryMemberDistribution {
    async fn accrue_settled(
        &self,
        tenant_id: &str,
        source_module: &str,
        order: &SettledOrder<'_>,
    ) -> Result<Vec<CommissionRecord>, ApiError> {
        let scoped = self.scoped();
        let rule = self.rule(tenant_id).await?;
        if !rule.enabled {
            return Ok(Vec::new());
        }
        let levels = scoped.levels.lock().expect("levels").clone();
        let (buyer, receivers) = {
            let members = scoped.members.lock().expect("members");
            let buyer = members
                .get(&(tenant_id.to_string(), order.buyer_id.to_string()))
                .cloned();
            let mut rows = Vec::new();
            if let Some(first) = buyer.as_ref().and_then(|buyer| {
                buyer
                    .inviter_id
                    .as_ref()
                    .and_then(|id| members.get(&(tenant_id.to_string(), id.clone())))
            }) {
                rows.push((1u8, first.clone()));
                if let Some(second) = first
                    .inviter_id
                    .as_ref()
                    .and_then(|id| members.get(&(tenant_id.to_string(), id.clone())))
                {
                    rows.push((2, second.clone()));
                }
            }
            (
                buyer,
                rows.into_iter()
                    .filter(|(_, row)| row.status == "active")
                    .collect::<Vec<_>>(),
            )
        };
        let catalog = scoped.catalog.lock().expect("catalog").clone();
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
        let now = now_ms();
        let frozen = rule.frozen_days > 0;
        let available_at = now.saturating_add((rule.frozen_days.max(0) as u64) * 86_400_000);
        let (created, evaluate) = {
            let mut commissions = scoped.commissions.lock().expect("commissions");
            let mut accounts = scoped.accounts.lock().expect("accounts");
            let mut ledger = scoped.ledger.lock().expect("ledger");
            let mut created = Vec::new();
            for (line, base_cents, quantity, source_id) in &units {
                for (tier, receiver) in &receivers {
                    let level = crate::policy::level_for_member(&levels, receiver).cloned();
                    let level_id = level.as_ref().map(|row| row.id.as_str());
                    let layers: Vec<Option<&DistributionCatalogRule>> = match line {
                        Some(line) => vec![
                            find_catalog(
                                &catalog,
                                tenant_id,
                                source_module,
                                CatalogSubjectKind::Sku,
                                &line.sku_id,
                                level_id,
                            ),
                            find_catalog(
                                &catalog,
                                tenant_id,
                                source_module,
                                CatalogSubjectKind::Sku,
                                &line.sku_id,
                                None,
                            ),
                            find_catalog(
                                &catalog,
                                tenant_id,
                                source_module,
                                CatalogSubjectKind::Product,
                                &line.product_id,
                                level_id,
                            ),
                            find_catalog(
                                &catalog,
                                tenant_id,
                                source_module,
                                CatalogSubjectKind::Product,
                                &line.product_id,
                                None,
                            ),
                        ],
                        None => vec![None, None, None, None],
                    };
                    let tenant_rate = rule_tier_value(&rule, *tier);
                    let resolved = resolve_tier_rate(
                        rule.commission_mode,
                        tenant_rate,
                        level.as_ref(),
                        *tier,
                        &layers,
                    );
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
                    let amount = tier_amount(mode, value, *base_cents, *quantity);
                    if amount <= 0 {
                        continue;
                    }
                    let duplicate = commissions.iter().any(|row| {
                        row.tenant_id == tenant_id
                            && row.source_module == source_module
                            && row.source_id == *source_id
                            && row.receiver_id == receiver.member_id
                            && row.kind == CommissionKind::Order
                            && row.tier == *tier as i32
                            && row.region_level.is_none()
                    });
                    if duplicate {
                        continue;
                    }
                    let commission = CommissionRecord {
                        id: id("com"),
                        tenant_id: tenant_id.to_string(),
                        source_module: source_module.to_string(),
                        source_id: source_id.clone(),
                        buyer_id: order.buyer_id.to_string(),
                        receiver_id: receiver.member_id.clone(),
                        kind: CommissionKind::Order,
                        tier: *tier as i32,
                        level_id: level.as_ref().map(|row| row.id.clone()),
                        commission_mode: Some(mode),
                        region_level: None,
                        quantity: *quantity,
                        base_cents: *base_cents,
                        bps: if mode == CommissionMode::Percent {
                            value as i32
                        } else {
                            0
                        },
                        amount_cents: amount,
                        reversed_cents: 0,
                        status: if frozen { "frozen" } else { "available" }.into(),
                        product_id: line.as_ref().map(|line| line.product_id.clone()),
                        sku_id: line.as_ref().map(|line| line.sku_id.clone()),
                        available_at_unix_ms: if frozen { available_at } else { now },
                        created_at_unix_ms: now,
                        updated_at_unix_ms: now,
                    };
                    let account = account_for(&mut accounts, tenant_id, &receiver.member_id);
                    if frozen {
                        account.frozen_cents += amount;
                    } else {
                        account.available_cents += amount;
                    }
                    account.version += 1;
                    account.updated_at_unix_ms = now;
                    ledger.push(DistributionLedgerEntry {
                        id: id("dled"),
                        tenant_id: tenant_id.to_string(),
                        member_id: receiver.member_id.clone(),
                        kind: if frozen {
                            "commission_frozen".into()
                        } else {
                            "commission_available".into()
                        },
                        amount_cents: amount,
                        commission_id: Some(commission.id.clone()),
                        withdrawal_id: None,
                        note: Some(format!("{source_module}:{source_id} tier {tier}")),
                        created_at_unix_ms: now,
                    });
                    commissions.push(commission.clone());
                    created.push(commission);
                }
            }
            if let Some(buyer) = buyer
                .as_ref()
                .filter(|buyer| rule.self_purchase_enabled && buyer.status == "active")
            {
                let level = crate::policy::level_for_member(&levels, buyer).cloned();
                let raw = crate::policy::self_rate(&rule, level.as_ref());
                for (line, base_cents, quantity, source_id) in &units {
                    let value = match rule.commission_mode {
                        CommissionMode::Percent => {
                            self.effective_bps(*base_cents, raw as i32) as i64
                        }
                        CommissionMode::Fixed => raw,
                    };
                    let amount = tier_amount(rule.commission_mode, value, *base_cents, *quantity);
                    if amount <= 0 {
                        continue;
                    }
                    let duplicate = commissions.iter().any(|row| {
                        row.tenant_id == tenant_id
                            && row.source_module == source_module
                            && row.source_id == *source_id
                            && row.receiver_id == order.buyer_id
                            && row.kind == CommissionKind::SelfPurchase
                            && row.region_level.is_none()
                    });
                    if duplicate {
                        continue;
                    }
                    let commission = CommissionRecord {
                        id: id("com"),
                        tenant_id: tenant_id.to_string(),
                        source_module: source_module.to_string(),
                        source_id: source_id.clone(),
                        buyer_id: order.buyer_id.to_string(),
                        receiver_id: order.buyer_id.to_string(),
                        kind: CommissionKind::SelfPurchase,
                        tier: 0,
                        level_id: level.as_ref().map(|row| row.id.clone()),
                        commission_mode: Some(rule.commission_mode),
                        region_level: None,
                        quantity: *quantity,
                        base_cents: *base_cents,
                        bps: if rule.commission_mode == CommissionMode::Percent {
                            value as i32
                        } else {
                            0
                        },
                        amount_cents: amount,
                        reversed_cents: 0,
                        status: if frozen { "frozen" } else { "available" }.into(),
                        product_id: line.as_ref().map(|line| line.product_id.clone()),
                        sku_id: line.as_ref().map(|line| line.sku_id.clone()),
                        available_at_unix_ms: if frozen { available_at } else { now },
                        created_at_unix_ms: now,
                        updated_at_unix_ms: now,
                    };
                    let account = account_for(&mut accounts, tenant_id, order.buyer_id);
                    if frozen {
                        account.frozen_cents += amount;
                    } else {
                        account.available_cents += amount;
                    }
                    account.version += 1;
                    account.updated_at_unix_ms = now;
                    ledger.push(DistributionLedgerEntry {
                        id: id("dled"),
                        tenant_id: tenant_id.to_string(),
                        member_id: order.buyer_id.to_string(),
                        kind: if frozen {
                            "commission_frozen".into()
                        } else {
                            "commission_available".into()
                        },
                        amount_cents: amount,
                        commission_id: Some(commission.id.clone()),
                        withdrawal_id: None,
                        note: Some(format!("self {source_module}:{source_id}")),
                        created_at_unix_ms: now,
                    });
                    commissions.push(commission.clone());
                    created.push(commission);
                }
            }

            if let Some(region) = order.region {
                let agents = scoped.region_agents.lock().expect("region agents");
                for (region_level, code) in [
                    (RegionLevel::District, region.district_code.as_deref()),
                    (RegionLevel::City, region.city_code.as_deref()),
                    (RegionLevel::Province, region.province_code.as_deref()),
                ] {
                    let Some(code) = code else { continue };
                    let Some(agent) = crate::network::memory_regions::region_agent(
                        &agents,
                        tenant_id,
                        region_level,
                        code,
                    ) else {
                        continue;
                    };
                    let (mode, raw) = crate::policy::region_rate(&rule, agent);
                    let value = match mode {
                        CommissionMode::Percent => {
                            self.effective_bps(order.paid_cents, raw as i32) as i64
                        }
                        CommissionMode::Fixed => raw,
                    };
                    let amount = tier_amount(mode, value, order.paid_cents, 1);
                    if amount <= 0 {
                        continue;
                    }
                    let region_label = region_level.as_str();
                    let duplicate = commissions.iter().any(|row| {
                        row.tenant_id == tenant_id
                            && row.source_module == source_module
                            && row.source_id == order.order_id
                            && row.receiver_id == agent.member_id
                            && row.kind == CommissionKind::Region
                            && row.region_level.as_deref() == Some(region_label)
                    });
                    if duplicate {
                        continue;
                    }
                    let commission = CommissionRecord {
                        id: id("com"),
                        tenant_id: tenant_id.to_string(),
                        source_module: source_module.to_string(),
                        source_id: order.order_id.to_string(),
                        buyer_id: order.buyer_id.to_string(),
                        receiver_id: agent.member_id.clone(),
                        kind: CommissionKind::Region,
                        tier: 0,
                        level_id: None,
                        commission_mode: Some(mode),
                        region_level: Some(region_label.to_string()),
                        quantity: 1,
                        base_cents: order.paid_cents,
                        bps: if mode == CommissionMode::Percent {
                            value as i32
                        } else {
                            0
                        },
                        amount_cents: amount,
                        reversed_cents: 0,
                        status: if frozen { "frozen" } else { "available" }.into(),
                        product_id: None,
                        sku_id: None,
                        available_at_unix_ms: if frozen { available_at } else { now },
                        created_at_unix_ms: now,
                        updated_at_unix_ms: now,
                    };
                    let account = account_for(&mut accounts, tenant_id, &agent.member_id);
                    if frozen {
                        account.frozen_cents += amount;
                    } else {
                        account.available_cents += amount;
                    }
                    account.version += 1;
                    account.updated_at_unix_ms = now;
                    ledger.push(DistributionLedgerEntry {
                        id: id("dled"),
                        tenant_id: tenant_id.to_string(),
                        member_id: agent.member_id.clone(),
                        kind: if frozen {
                            "commission_frozen".into()
                        } else {
                            "commission_available".into()
                        },
                        amount_cents: amount,
                        commission_id: Some(commission.id.clone()),
                        withdrawal_id: None,
                        note: Some(format!("region {region_label} {code}")),
                        created_at_unix_ms: now,
                    });
                    commissions.push(commission.clone());
                    created.push(commission);
                }
            }

            let mut evaluate: Vec<String> = receivers
                .iter()
                .map(|(_, row)| row.member_id.clone())
                .collect();
            if rule.self_purchase_enabled {
                if let Some(buyer) = buyer.as_ref() {
                    evaluate.push(buyer.member_id.clone());
                }
            }
            evaluate.sort();
            evaluate.dedup();
            (created, evaluate)
        };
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
        let scoped = self.scoped();
        if refund_cents <= 0 {
            return Ok(0);
        }
        let prefix = format!("{order_id}#");
        let line_refunds: std::collections::BTreeMap<String, i64> = lines
            .iter()
            .map(|line| (line_source_id(order_id, &line.sku_id), line.refund_cents))
            .collect();
        let mut commissions = scoped.commissions.lock().expect("commissions");
        let total_base: i64 = {
            let mut bases: std::collections::BTreeMap<&str, i64> =
                std::collections::BTreeMap::new();
            for row in commissions.iter().filter(|row| {
                row.tenant_id == tenant_id
                    && row.source_module == source_module
                    && row.kind != CommissionKind::Invite
                    && row.status != "cancelled"
                    && (row.source_id == order_id || row.source_id.starts_with(&prefix))
            }) {
                let base = row.base_cents.max(0);
                bases
                    .entry(row.source_id.as_str())
                    .and_modify(|value| *value = (*value).max(base))
                    .or_insert(base);
            }
            bases.values().sum()
        };
        if total_base <= 0 {
            return Ok(0);
        }
        let mut accounts = scoped.accounts.lock().expect("accounts");
        let mut ledger = scoped.ledger.lock().expect("ledger");
        let now = now_ms();
        let mut adjusted = 0;
        for commission in commissions.iter_mut().filter(|row| {
            row.tenant_id == tenant_id
                && row.source_module == source_module
                && row.kind != CommissionKind::Invite
                && row.status != "cancelled"
                && (row.source_id == order_id || row.source_id.starts_with(&prefix))
        }) {
            let remaining = commission.amount_cents - commission.reversed_cents;
            if remaining <= 0 || commission.base_cents <= 0 {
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
            commission.updated_at_unix_ms = now;
            if commission.reversed_cents >= commission.amount_cents {
                commission.status = "cancelled".into();
            }
            let account = account_for(&mut accounts, tenant_id, &commission.receiver_id);
            if was_frozen {
                account.frozen_cents -= reverse;
            } else {
                account.available_cents -= reverse;
            }
            account.version += 1;
            account.updated_at_unix_ms = now;
            ledger.push(DistributionLedgerEntry {
                id: id("dled"),
                tenant_id: tenant_id.to_string(),
                member_id: commission.receiver_id.clone(),
                kind: "commission_refund".into(),
                amount_cents: -reverse,
                commission_id: Some(commission.id.clone()),
                withdrawal_id: None,
                note: Some(format!("refund {source_module}:{}", commission.source_id)),
                created_at_unix_ms: now,
            });
            adjusted += 1;
        }
        Ok(adjusted)
    }
}
