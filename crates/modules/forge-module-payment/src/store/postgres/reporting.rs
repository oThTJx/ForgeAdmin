use super::*;

#[async_trait::async_trait]
impl PaymentReporting for PgPaymentStore {
    async fn payment_health(
        &self,
        tenant_id: &str,
        now_unix: u64,
    ) -> Result<PaymentHealth, String> {
        let now = now_unix as i64;
        let row = sqlx::query(
            r#"
SELECT
  (SELECT count(*) FROM payment_attempts
    WHERE tenant_id = $1 AND status = 'pending'
      AND created_at <= to_timestamp($2 - 2100))::bigint AS pending_over_35m,
  (SELECT count(*) FROM payment_attempts
    WHERE tenant_id = $1 AND status = 'unknown'
      AND created_at <= to_timestamp($2 - 900))::bigint AS unknown_over_15m,
  (SELECT count(*) FROM payment_refunds
    WHERE tenant_id = $1 AND status IN ('submitting','pending','unknown')
      AND created_at <= to_timestamp($2 - 1800))::bigint AS refund_pending_over_30m,
  (SELECT count(*) FROM payment_notifications
    WHERE tenant_id = $1
      AND created_at >= to_timestamp($2 - 3600))::bigint AS notifications_last_hour
"#,
        )
        .bind(tenant_id)
        .bind(now)
        .fetch_one(self.db.pool())
        .await
        .map_err(map_error)?;
        Ok(PaymentHealth {
            pending_over_35m: row
                .try_get::<i64, _>("pending_over_35m")
                .map_err(map_error)? as u64,
            unknown_over_15m: row
                .try_get::<i64, _>("unknown_over_15m")
                .map_err(map_error)? as u64,
            refund_pending_over_30m: row
                .try_get::<i64, _>("refund_pending_over_30m")
                .map_err(map_error)? as u64,
            notifications_last_hour: row
                .try_get::<i64, _>("notifications_last_hour")
                .map_err(map_error)? as u64,
        })
    }

    async fn list_attempts_between(
        &self,
        tenant_id: &str,
        from_unix: u64,
        to_unix: u64,
        limit: u64,
    ) -> Result<Vec<PaymentAttemptRecord>, String> {
        let query = format!(
            "{ATTEMPT_SELECT} WHERE tenant_id = $1 \
             AND created_at >= to_timestamp($2) AND created_at < to_timestamp($3) \
             ORDER BY created_at, id LIMIT $4"
        );
        let rows = sqlx::query(sqlx::AssertSqlSafe(query))
            .bind(tenant_id)
            .bind(from_unix as i64)
            .bind(to_unix as i64)
            .bind(limit as i64)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_error)?;
        rows.into_iter().map(attempt_from_row).collect()
    }

    async fn list_refunds_between(
        &self,
        tenant_id: &str,
        from_unix: u64,
        to_unix: u64,
        limit: u64,
    ) -> Result<Vec<PaymentRefundRecord>, String> {
        let query = format!(
            "{REFUND_SELECT} WHERE tenant_id = $1 \
             AND created_at >= to_timestamp($2) AND created_at < to_timestamp($3) \
             ORDER BY created_at, id LIMIT $4"
        );
        let rows = sqlx::query(sqlx::AssertSqlSafe(query))
            .bind(tenant_id)
            .bind(from_unix as i64)
            .bind(to_unix as i64)
            .bind(limit as i64)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_error)?;
        rows.into_iter().map(refund_from_row).collect()
    }
}
