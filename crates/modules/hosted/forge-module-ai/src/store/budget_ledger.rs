use super::*;

#[derive(Clone)]
pub struct PgBudgetLedger {
    db: PgDatabase,
}

impl PgBudgetLedger {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }
}

impl BudgetLedger for PgBudgetLedger {
    fn reserve(&self, request: ReserveRequest<'_>) -> Result<ReserveOutcome, BudgetLedgerError> {
        let pool = self.db.pool().clone();
        let policy_id = request.policy.id.clone();
        let request_id = request.request_id.to_string();
        let estimated_micros = request.estimated_micros;
        let now_u64 = request.now_unix_ms;
        futures_executor_block_on(async move {
            let estimated = estimated_micros as i64;
            let now = now_u64 as i64;
            let mut tx = pool.begin().await.map_err(ledger_db)?;

            let Some(policy) = sqlx::query(
                r#"SELECT budget_window, budget_micros, hard_stop, alert_thresholds_bps, status
                   FROM forge_ai_budget_policy WHERE id=$1 FOR UPDATE"#,
            )
            .bind(&policy_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(ledger_db)?
            else {
                return Err(BudgetLedgerError::Backend(format!(
                    "budget policy `{policy_id}` not found"
                )));
            };

            let window = BudgetWindow::parse(policy.get::<String, _>("budget_window").as_str())
                .unwrap_or_default();
            let limit_micros = policy.get::<i64, _>("budget_micros").max(0) as u64;
            let hard_stop = policy.get::<bool, _>("hard_stop");
            let thresholds = thresholds_from_value(policy.get("alert_thresholds_bps"));
            let window_start = window_start_unix_ms(window, now_u64) as i64;

            if policy.get::<String, _>("status") != "active" {
                tx.commit().await.map_err(ledger_db)?;
                return Ok(ReserveOutcome::Denied(BudgetDeny {
                    policy_id,
                    window_start_unix_ms: window_start.max(0) as u64,
                    limit_micros,
                    spent_micros: 0,
                    reserved_micros: 0,
                    estimated_micros,
                }));
            }

            let existing = sqlx::query(
                r#"SELECT window_start_unix_ms, reserved_micros, status, expires_at_unix_ms
                   FROM forge_ai_budget_reservation
                   WHERE policy_id=$1 AND request_id=$2
                   FOR UPDATE"#,
            )
            .bind(&policy_id)
            .bind(&request_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(ledger_db)?;

            if let Some(existing) = &existing {
                let state: String = existing.get("status");
                let expires: i64 = existing.get("expires_at_unix_ms");
                if state == "settled" {
                    tx.commit().await.map_err(ledger_db)?;
                    return Ok(ReserveOutcome::AlreadySettled(lease_from_row(
                        &policy_id,
                        &request_id,
                        existing,
                    )));
                }
                if state == "reserved" && expires > now {
                    tx.commit().await.map_err(ledger_db)?;
                    return Ok(ReserveOutcome::Reserved(lease_from_row(
                        &policy_id,
                        &request_id,
                        existing,
                    )));
                }
            }

            sqlx::query(
                r#"UPDATE forge_ai_budget_reservation SET status='released'
                   WHERE policy_id=$1 AND status='reserved' AND expires_at_unix_ms <= $2"#,
            )
            .bind(&policy_id)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(ledger_db)?;

            sqlx::query(
                r#"INSERT INTO forge_ai_budget_ledger
                   (policy_id, window_start_unix_ms, spent_micros, updated_at_unix_ms)
                   VALUES ($1,$2,0,$3)
                   ON CONFLICT (policy_id, window_start_unix_ms, tenant_product_id) DO NOTHING"#,
            )
            .bind(&policy_id)
            .bind(window_start)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(ledger_db)?;

            let spent = sqlx::query(
                r#"SELECT spent_micros FROM forge_ai_budget_ledger
                   WHERE policy_id=$1 AND window_start_unix_ms=$2
                   FOR UPDATE"#,
            )
            .bind(&policy_id)
            .bind(window_start)
            .fetch_one(&mut *tx)
            .await
            .map_err(ledger_db)?
            .get::<i64, _>("spent_micros")
            .max(0) as u64;

            let reserved = sqlx::query(
                r#"SELECT COALESCE(SUM(reserved_micros),0)::bigint AS reserved
                   FROM forge_ai_budget_reservation
                   WHERE policy_id=$1 AND window_start_unix_ms=$2
                     AND status='reserved' AND expires_at_unix_ms > $3"#,
            )
            .bind(&policy_id)
            .bind(window_start)
            .bind(now)
            .fetch_one(&mut *tx)
            .await
            .map_err(ledger_db)?
            .get::<i64, _>("reserved")
            .max(0) as u64;

            let pressure = spent.saturating_add(reserved);
            if hard_stop && pressure.saturating_add(estimated_micros) > limit_micros {
                emit_alerts(
                    &mut tx,
                    &policy_id,
                    window_start,
                    pressure,
                    limit_micros,
                    &thresholds,
                    now,
                )
                .await?;
                tx.commit().await.map_err(ledger_db)?;
                return Ok(ReserveOutcome::Denied(BudgetDeny {
                    policy_id,
                    window_start_unix_ms: window_start.max(0) as u64,
                    limit_micros,
                    spent_micros: spent,
                    reserved_micros: reserved,
                    estimated_micros,
                }));
            }

            let expires = now.saturating_add(DEFAULT_RESERVATION_TTL_MS as i64);
            if existing.is_some() {
                sqlx::query(
                    r#"UPDATE forge_ai_budget_reservation
                       SET window_start_unix_ms=$3, reserved_micros=$4,
                           status='reserved', expires_at_unix_ms=$5
                       WHERE policy_id=$1 AND request_id=$2"#,
                )
                .bind(&policy_id)
                .bind(&request_id)
                .bind(window_start)
                .bind(estimated)
                .bind(expires)
                .execute(&mut *tx)
                .await
                .map_err(ledger_db)?;
            } else {
                sqlx::query(
                    r#"INSERT INTO forge_ai_budget_reservation
                       (policy_id, request_id, window_start_unix_ms, reserved_micros,
                        status, expires_at_unix_ms, created_at_unix_ms)
                       VALUES ($1,$2,$3,$4,'reserved',$5,$6)"#,
                )
                .bind(&policy_id)
                .bind(&request_id)
                .bind(window_start)
                .bind(estimated)
                .bind(expires)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(ledger_db)?;
            }

            tx.commit().await.map_err(ledger_db)?;
            Ok(ReserveOutcome::Reserved(BudgetLease {
                policy_id,
                request_id,
                window_start_unix_ms: window_start.max(0) as u64,
                reserved_micros: estimated_micros,
            }))
        })
    }

    fn settle(
        &self,
        lease: &BudgetLease,
        actual_micros: u64,
        now_unix_ms: u64,
    ) -> Result<(), BudgetLedgerError> {
        let pool = self.db.pool().clone();
        let policy_id = lease.policy_id.clone();
        let request_id = lease.request_id.clone();
        futures_executor_block_on(async move {
            let actual = actual_micros as i64;
            let now = now_unix_ms as i64;
            let mut tx = pool.begin().await.map_err(ledger_db)?;
            let Some(row) = sqlx::query(
                r#"SELECT window_start_unix_ms, status
                   FROM forge_ai_budget_reservation
                   WHERE policy_id=$1 AND request_id=$2
                   FOR UPDATE"#,
            )
            .bind(&policy_id)
            .bind(&request_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(ledger_db)?
            else {
                tx.commit().await.map_err(ledger_db)?;
                return Ok(());
            };
            if row.get::<String, _>("status") == "settled" {
                tx.commit().await.map_err(ledger_db)?;
                return Ok(());
            }

            let window_start: i64 = row.get("window_start_unix_ms");
            sqlx::query(
                r#"INSERT INTO forge_ai_budget_ledger
                   (policy_id, window_start_unix_ms, spent_micros, updated_at_unix_ms)
                   VALUES ($1,$2,$3,$4)
                   ON CONFLICT (policy_id, window_start_unix_ms, tenant_product_id) DO UPDATE SET
                     spent_micros = forge_ai_budget_ledger.spent_micros
                                    + EXCLUDED.spent_micros,
                     updated_at_unix_ms = EXCLUDED.updated_at_unix_ms"#,
            )
            .bind(&policy_id)
            .bind(window_start)
            .bind(actual)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(ledger_db)?;
            sqlx::query(
                r#"UPDATE forge_ai_budget_reservation
                   SET status='settled', reserved_micros=0
                   WHERE policy_id=$1 AND request_id=$2"#,
            )
            .bind(&policy_id)
            .bind(&request_id)
            .execute(&mut *tx)
            .await
            .map_err(ledger_db)?;

            if let Some(policy) = sqlx::query(
                "SELECT budget_micros, alert_thresholds_bps FROM forge_ai_budget_policy WHERE id=$1",
            )
            .bind(&policy_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(ledger_db)?
            {
                let spent = sqlx::query(
                    r#"SELECT spent_micros FROM forge_ai_budget_ledger
                       WHERE policy_id=$1 AND window_start_unix_ms=$2"#,
                )
                .bind(&policy_id)
                .bind(window_start)
                .fetch_one(&mut *tx)
                .await
                .map_err(ledger_db)?
                .get::<i64, _>("spent_micros")
                .max(0) as u64;
                let limit = policy.get::<i64, _>("budget_micros").max(0) as u64;
                let thresholds = thresholds_from_value(policy.get("alert_thresholds_bps"));
                emit_alerts(
                    &mut tx,
                    &policy_id,
                    window_start,
                    spent,
                    limit,
                    &thresholds,
                    now,
                )
                .await?;
            }

            tx.commit().await.map_err(ledger_db)?;
            Ok(())
        })
    }

    fn release(&self, lease: &BudgetLease) -> Result<(), BudgetLedgerError> {
        let pool = self.db.pool().clone();
        let policy_id = lease.policy_id.clone();
        let request_id = lease.request_id.clone();
        futures_executor_block_on(async move {
            sqlx::query(
                r#"UPDATE forge_ai_budget_reservation
                   SET status='released', reserved_micros=0
                   WHERE policy_id=$1 AND request_id=$2 AND status='reserved'"#,
            )
            .bind(&policy_id)
            .bind(&request_id)
            .execute(&pool)
            .await
            .map_err(ledger_db)?;
            Ok(())
        })
    }

    fn snapshot(
        &self,
        policy: &BudgetPolicyRecord,
        now_unix_ms: u64,
    ) -> Result<BudgetStatusView, BudgetLedgerError> {
        let pool = self.db.pool().clone();
        let policy = policy.clone();
        futures_executor_block_on(async move {
            let window_start = window_start_unix_ms(policy.budget_window, now_unix_ms) as i64;
            let spent = sqlx::query(
                r#"SELECT spent_micros FROM forge_ai_budget_ledger
                   WHERE policy_id=$1 AND window_start_unix_ms=$2"#,
            )
            .bind(&policy.id)
            .bind(window_start)
            .fetch_optional(&pool)
            .await
            .map_err(ledger_db)?
            .map(|row| row.get::<i64, _>("spent_micros").max(0) as u64)
            .unwrap_or(0);
            let reserved = sqlx::query(
                r#"SELECT COALESCE(SUM(reserved_micros),0)::bigint AS reserved
                   FROM forge_ai_budget_reservation
                   WHERE policy_id=$1 AND window_start_unix_ms=$2
                     AND status='reserved' AND expires_at_unix_ms > $3"#,
            )
            .bind(&policy.id)
            .bind(window_start)
            .bind(now_unix_ms as i64)
            .fetch_one(&pool)
            .await
            .map_err(ledger_db)?
            .get::<i64, _>("reserved")
            .max(0) as u64;
            Ok(compute_status(&policy, spent, reserved, now_unix_ms))
        })
    }

    fn active_reservation_count(&self, policy_id: &str) -> Result<u64, BudgetLedgerError> {
        let pool = self.db.pool().clone();
        let policy_id = policy_id.to_string();
        futures_executor_block_on(async move {
            let count = sqlx::query(
                r#"SELECT COUNT(*)::bigint AS count FROM forge_ai_budget_reservation
                   WHERE policy_id=$1 AND status='reserved' AND expires_at_unix_ms > $2"#,
            )
            .bind(policy_id)
            .bind(now_unix_ms())
            .fetch_one(&pool)
            .await
            .map_err(ledger_db)?
            .get::<i64, _>("count")
            .max(0);
            Ok(count as u64)
        })
    }

    fn alerts(&self, limit: usize) -> Result<Vec<BudgetAlertRecord>, BudgetLedgerError> {
        let pool = self.db.pool().clone();
        futures_executor_block_on(async move {
            let rows = sqlx::query(
                r#"SELECT e.policy_id, p.name AS policy_name, p.tenant_id, p.route,
                          e.window_start_unix_ms, e.threshold_bps, e.spent_micros,
                          e.created_at_unix_ms
                   FROM forge_ai_budget_alert_event e
                   JOIN forge_ai_budget_policy p ON p.id = e.policy_id
                   ORDER BY e.created_at_unix_ms DESC, e.policy_id
                   LIMIT $1"#,
            )
            .bind(limit.max(1) as i64)
            .fetch_all(&pool)
            .await
            .map_err(ledger_db)?;
            Ok(rows
                .into_iter()
                .map(|row| BudgetAlertRecord {
                    policy_id: row.get("policy_id"),
                    policy_name: row.get("policy_name"),
                    tenant_id: row.get("tenant_id"),
                    route: row.get("route"),
                    window_start_unix_ms: row.get::<i64, _>("window_start_unix_ms").max(0) as u64,
                    threshold_bps: row.get::<i32, _>("threshold_bps").max(0) as u32,
                    spent_micros: row.get::<i64, _>("spent_micros").max(0) as u64,
                    created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms").max(0) as u64,
                })
                .collect())
        })
    }
}

