use super::*;

#[async_trait]
impl CommissionAccrual for PgMemberDistribution {
    async fn on_paid(
        &self,
        tenant_id: &str,
        buyer_id: &str,
        source_module: &str,
        source_id: &str,
        base_cents: i64,
    ) -> Result<Vec<CommissionRecord>, ApiError> {
        if base_cents <= 0 {
            return Ok(Vec::new());
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let rule = load_rule_tx(&mut tx, tenant_id).await?;
        if !rule.enabled {
            return Ok(Vec::new());
        }
        let buyer = sqlx::query(
            "SELECT inviter_id FROM distribution_member
             WHERE tenant_id=$1 AND member_id=$2",
        )
        .bind(tenant_id)
        .bind(buyer_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_err)?;
        let Some(buyer) = buyer else {
            return Ok(Vec::new());
        };
        let Some(first_id) = buyer.get::<Option<String>, _>("inviter_id") else {
            return Ok(Vec::new());
        };
        let first =
            sqlx::query("SELECT * FROM distribution_member WHERE tenant_id=$1 AND member_id=$2")
                .bind(tenant_id)
                .bind(&first_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_err)?;
        let Some(first) = first else {
            return Ok(Vec::new());
        };
        let first = distributor_from(&first);
        let first_bps = self.effective_bps(base_cents, rule.first_bps);
        let second_bps = if rule.first_bps > 0 {
            (rule.second_bps as i64 * first_bps as i64 / rule.first_bps as i64) as i32
        } else {
            rule.second_bps
        };
        let mut candidates = vec![(1, first.clone(), first_bps)];
        if let Some(second_id) = first.inviter_id.clone() {
            let second = sqlx::query(
                "SELECT * FROM distribution_member WHERE tenant_id=$1 AND member_id=$2",
            )
            .bind(tenant_id)
            .bind(&second_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?;
            if let Some(second) = second {
                candidates.push((2, distributor_from(&second), second_bps));
            }
        }
        let now = now_ms();
        let mut created = Vec::new();
        for (tier, receiver, bps) in candidates {
            if bps <= 0 || receiver.status != "active" {
                continue;
            }
            let amount = base_cents.saturating_mul(bps as i64) / 10_000;
            if amount <= 0 {
                continue;
            }
            let frozen = rule.frozen_days > 0;
            let available_at = if frozen {
                now + rule.frozen_days * 86_400_000
            } else {
                now
            };
            let row = sqlx::query(
                "INSERT INTO distribution_commission
                 (id,tenant_id,source_module,source_id,buyer_id,receiver_id,tier,base_cents,bps,amount_cents,reversed_cents,status,available_at_unix_ms,created_at_unix_ms,updated_at_unix_ms)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,0,$11,$12,$13,$13)
                 ON CONFLICT (tenant_id,source_module,source_id,receiver_id,tier) DO NOTHING
                 RETURNING *",
            )
            .bind(id("com"))
            .bind(tenant_id)
            .bind(source_module)
            .bind(source_id)
            .bind(buyer_id)
            .bind(&receiver.member_id)
            .bind(tier)
            .bind(base_cents)
            .bind(bps)
            .bind(amount)
            .bind(if frozen { "frozen" } else { "available" })
            .bind(available_at)
            .bind(now)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_err)?;
            let Some(row) = row else {
                continue;
            };
            let commission = commission_from(&row);
            if frozen {
                sqlx::query(
                    "INSERT INTO distribution_account (tenant_id, member_id, frozen_cents)
                     VALUES ($1,$2,$3)
                     ON CONFLICT (tenant_id, member_id) DO UPDATE SET
                       frozen_cents=distribution_account.frozen_cents+EXCLUDED.frozen_cents,
                       version=distribution_account.version+1, updated_at_unix_ms=$4",
                )
                .bind(tenant_id)
                .bind(&receiver.member_id)
                .bind(amount)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(map_err)?;
            } else {
                sqlx::query(
                    "INSERT INTO distribution_account (tenant_id, member_id, available_cents)
                     VALUES ($1,$2,$3)
                     ON CONFLICT (tenant_id, member_id) DO UPDATE SET
                       available_cents=distribution_account.available_cents+EXCLUDED.available_cents,
                       version=distribution_account.version+1, updated_at_unix_ms=$4",
                )
                .bind(tenant_id)
                .bind(&receiver.member_id)
                .bind(amount)
                .bind(now)
                .execute(&mut *tx)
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
            .bind(&receiver.member_id)
            .bind(if frozen {
                "commission_frozen"
            } else {
                "commission_available"
            })
            .bind(amount)
            .bind(&commission.id)
            .bind(format!("{source_module}:{source_id} tier {tier}"))
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(map_err)?;
            created.push(commission);
        }
        tx.commit().await.map_err(map_err)?;
        Ok(created)
    }

    async fn on_refund(
        &self,
        tenant_id: &str,
        source_module: &str,
        source_id: &str,
        refund_cents: i64,
    ) -> Result<usize, ApiError> {
        if refund_cents <= 0 {
            return Ok(0);
        }
        let mut tx = self.pool().begin().await.map_err(map_err)?;
        let rows = sqlx::query(
            "SELECT * FROM distribution_commission
             WHERE tenant_id=$1 AND source_module=$2 AND source_id=$3
               AND status <> 'cancelled'
             FOR UPDATE",
        )
        .bind(tenant_id)
        .bind(source_module)
        .bind(source_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(map_err)?;
        let now = now_ms();
        let mut adjusted = 0;
        for row in rows {
            let mut commission = commission_from(&row);
            let remaining = commission.amount_cents - commission.reversed_cents;
            if remaining <= 0 || commission.base_cents <= 0 {
                continue;
            }
            let reverse = (commission.amount_cents.saturating_mul(refund_cents)
                / commission.base_cents)
                .min(remaining);
            if reverse <= 0 {
                continue;
            }
            let was_frozen = commission.status == "frozen";
            commission.reversed_cents += reverse;
            if commission.reversed_cents >= commission.amount_cents {
                commission.status = "cancelled".into();
            }
            commission.updated_at_unix_ms = now as u64;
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
            .bind(format!("refund {source_module}:{source_id}"))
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
