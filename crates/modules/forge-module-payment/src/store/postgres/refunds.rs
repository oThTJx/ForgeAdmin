use super::*;

#[async_trait::async_trait]
impl PaymentRefunds for PgPaymentStore {
    async fn get_refund_by_out_refund_no(
        &self,
        tenant_id: &str,
        out_refund_no: &str,
    ) -> Result<Option<PaymentRefundRecord>, String> {
        let query = format!("{REFUND_SELECT} WHERE tenant_id = $1 AND out_refund_no = $2");
        let row = sqlx::query(sqlx::AssertSqlSafe(query))
            .bind(tenant_id)
            .bind(out_refund_no)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_error)?;
        row.map(refund_from_row).transpose()
    }

    async fn create_refund(
        &self,
        refund: PaymentRefundRecord,
    ) -> Result<PaymentRefundRecord, String> {
        let mut tx = self.db.pool().begin().await.map_err(map_error)?;
        let attempt = sqlx::query(
            "SELECT amount_minor, status FROM payment_attempts \
             WHERE tenant_id = $1 AND id = $2 FOR UPDATE",
        )
        .bind(&refund.tenant_id)
        .bind(refund.attempt_id.as_str())
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_error)?
        .ok_or_else(|| "PAYMENT_NOT_FOUND".to_string())?;
        let attempt_amount: i64 = attempt.try_get("amount_minor").map_err(map_error)?;
        let attempt_status = PaymentAttemptStatus::parse(
            &attempt.try_get::<String, _>("status").map_err(map_error)?,
        )
        .map_err(|error| error.to_string())?;
        if !matches!(
            attempt_status,
            PaymentAttemptStatus::Paid
                | PaymentAttemptStatus::Refunding
                | PaymentAttemptStatus::PartiallyRefunded
        ) {
            tx.rollback().await.map_err(map_error)?;
            return Err("PAYMENT_STATE_CONFLICT: attempt is not refundable".into());
        }
        let existing = sqlx::query(sqlx::AssertSqlSafe(format!(
            "{REFUND_SELECT} WHERE tenant_id = $1 AND attempt_id = $2 \
             AND idempotency_key = $3 LIMIT 1"
        )))
        .bind(&refund.tenant_id)
        .bind(refund.attempt_id.as_str())
        .bind(&refund.idempotency_key)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_error)?;
        if let Some(row) = existing {
            let existing = refund_from_row(row)?;
            tx.rollback().await.map_err(map_error)?;
            if existing.request_sha256 != refund.request_sha256 {
                return Err("PAYMENT_IDEMPOTENCY_CONFLICT: refund request differs".into());
            }
            return Ok(existing);
        }
        let (reserved,): (i64,) = sqlx::query_as(
            "SELECT COALESCE(SUM(amount_minor), 0)::bigint FROM payment_refunds \
             WHERE tenant_id = $1 AND attempt_id = $2 \
             AND (status NOT IN ('failed', 'closed') \
                  OR (status = 'failed' AND failure_code = $3))",
        )
        .bind(&refund.tenant_id)
        .bind(refund.attempt_id.as_str())
        .bind(crate::REFUND_ABNORMAL_FAILURE_CODE)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_error)?;
        if refund.amount_minor > attempt_amount.saturating_sub(reserved) {
            tx.rollback().await.map_err(map_error)?;
            return Err("PAYMENT_AMOUNT_MISMATCH: refund exceeds remaining amount".into());
        }
        sqlx::query(
            r#"INSERT INTO payment_refunds
                 (id, tenant_id, attempt_id, out_refund_no, amount_minor, currency,
                  status, provider_refund_id, idempotency_key, request_sha256,
                  failure_code, failure_message, created_at, updated_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,to_timestamp($13),
                       to_timestamp($13))
               ON CONFLICT DO NOTHING"#,
        )
        .bind(refund.id.as_str())
        .bind(&refund.tenant_id)
        .bind(refund.attempt_id.as_str())
        .bind(&refund.out_refund_no)
        .bind(refund.amount_minor)
        .bind(&refund.currency)
        .bind(refund.status.as_str())
        .bind(&refund.provider_refund_id)
        .bind(&refund.idempotency_key)
        .bind(&refund.request_sha256)
        .bind(&refund.failure_code)
        .bind(&refund.failure_message)
        .bind(refund.created_at_unix as i64)
        .execute(&mut *tx)
        .await
        .map_err(map_error)?;
        sqlx::query(
            "UPDATE payment_attempts SET status = 'refunding', updated_at = to_timestamp($3) \
             WHERE tenant_id = $1 AND id = $2 \
             AND status IN ('paid', 'partially_refunded', 'refunding')",
        )
        .bind(&refund.tenant_id)
        .bind(refund.attempt_id.as_str())
        .bind(refund.updated_at_unix as i64)
        .execute(&mut *tx)
        .await
        .map_err(map_error)?;
        tx.commit().await.map_err(map_error)?;
        Ok(refund)
    }

    async fn get_refund(
        &self,
        tenant_id: &str,
        refund_id: &PaymentRefundId,
    ) -> Result<Option<PaymentRefundRecord>, String> {
        let query = format!("{REFUND_SELECT} WHERE tenant_id = $1 AND id = $2");
        let row = sqlx::query(sqlx::AssertSqlSafe(query))
            .bind(tenant_id)
            .bind(refund_id.as_str())
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_error)?;
        row.map(refund_from_row).transpose()
    }

    async fn list_refunds_for_attempt(
        &self,
        tenant_id: &str,
        attempt_id: &PaymentAttemptId,
    ) -> Result<Vec<PaymentRefundRecord>, String> {
        let query =
            format!("{REFUND_SELECT} WHERE tenant_id = $1 AND attempt_id = $2 ORDER BY created_at");
        let rows = sqlx::query(sqlx::AssertSqlSafe(query))
            .bind(tenant_id)
            .bind(attempt_id.as_str())
            .fetch_all(self.db.pool())
            .await
            .map_err(map_error)?;
        rows.into_iter().map(refund_from_row).collect()
    }

    async fn list_refunds(
        &self,
        tenant_id: &str,
        offset: u64,
        limit: u64,
    ) -> Result<(Vec<PaymentRefundRecord>, u64), String> {
        let (total,): (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM payment_refunds WHERE tenant_id = $1")
                .bind(tenant_id)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_error)?;
        let query = format!(
            "{REFUND_SELECT} WHERE tenant_id = $1 ORDER BY created_at DESC LIMIT $2 OFFSET $3"
        );
        let rows = sqlx::query(sqlx::AssertSqlSafe(query))
            .bind(tenant_id)
            .bind(limit as i64)
            .bind(offset as i64)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_error)?;
        Ok((
            rows.into_iter()
                .map(refund_from_row)
                .collect::<Result<Vec<_>, _>>()?,
            total.max(0) as u64,
        ))
    }

    async fn list_stale_submitting_refunds(
        &self,
        cutoff_unix: u64,
        limit: u64,
    ) -> Result<Vec<PaymentRefundRecord>, String> {
        let query = format!(
            "{REFUND_SELECT} WHERE status IN ('submitting', 'pending', 'unknown') \
             AND updated_at <= to_timestamp($1) \
             ORDER BY updated_at, id LIMIT $2"
        );
        let rows = sqlx::query(sqlx::AssertSqlSafe(query))
            .bind(cutoff_unix as i64)
            .bind(limit as i64)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_error)?;
        rows.into_iter().map(refund_from_row).collect()
    }

    async fn apply_refund_result(
        &self,
        refund: PaymentRefundRecord,
        expected_status: PaymentRefundStatus,
        enqueue_event: Option<EventEnvelope>,
    ) -> Result<PaymentRefundRecord, String> {
        let mut tx = self.db.pool().begin().await.map_err(map_error)?;
        let (attempt_amount,): (i64,) = sqlx::query_as(
            "SELECT amount_minor FROM payment_attempts \
             WHERE tenant_id = $1 AND id = $2 FOR UPDATE",
        )
        .bind(&refund.tenant_id)
        .bind(refund.attempt_id.as_str())
        .fetch_one(&mut *tx)
        .await
        .map_err(map_error)?;
        let updated = sqlx::query(
            r#"UPDATE payment_refunds
                  SET status = $3, provider_refund_id = $4, failure_code = $5,
                      failure_message = $6, updated_at = to_timestamp($7)
                WHERE tenant_id = $1 AND id = $2 AND status = $8"#,
        )
        .bind(&refund.tenant_id)
        .bind(refund.id.as_str())
        .bind(refund.status.as_str())
        .bind(&refund.provider_refund_id)
        .bind(&refund.failure_code)
        .bind(&refund.failure_message)
        .bind(refund.updated_at_unix as i64)
        .bind(expected_status.as_str())
        .execute(&mut *tx)
        .await
        .map_err(map_error)?;
        if updated.rows_affected() == 0 {
            tx.rollback().await.map_err(map_error)?;
            return Err("PAYMENT_STATE_CONFLICT: refund state mismatch".into());
        }
        let (succeeded,): (i64,) = sqlx::query_as(
            "SELECT COALESCE(SUM(amount_minor), 0)::bigint FROM payment_refunds \
             WHERE tenant_id = $1 AND attempt_id = $2 AND status = 'succeeded'",
        )
        .bind(&refund.tenant_id)
        .bind(refund.attempt_id.as_str())
        .fetch_one(&mut *tx)
        .await
        .map_err(map_error)?;
        if refund.status == PaymentRefundStatus::Succeeded && succeeded > attempt_amount {
            tx.rollback().await.map_err(map_error)?;
            return Err(format!(
                "PAYMENT_AMOUNT_MISMATCH: refund total {succeeded} exceeds paid amount {attempt_amount}"
            ));
        }
        let (active,): (i64,) = sqlx::query_as(
            "SELECT COUNT(*)::bigint FROM payment_refunds \
             WHERE tenant_id = $1 AND attempt_id = $2 \
             AND status IN ('submitting', 'pending', 'unknown')",
        )
        .bind(&refund.tenant_id)
        .bind(refund.attempt_id.as_str())
        .fetch_one(&mut *tx)
        .await
        .map_err(map_error)?;
        let next = if succeeded >= attempt_amount {
            PaymentAttemptStatus::Refunded
        } else if active > 0 {
            PaymentAttemptStatus::Refunding
        } else if succeeded > 0 {
            PaymentAttemptStatus::PartiallyRefunded
        } else {
            PaymentAttemptStatus::Paid
        };
        sqlx::query(
            "UPDATE payment_attempts SET status = $3, updated_at = to_timestamp($4) \
             WHERE tenant_id = $1 AND id = $2",
        )
        .bind(&refund.tenant_id)
        .bind(refund.attempt_id.as_str())
        .bind(next.as_str())
        .bind(refund.updated_at_unix as i64)
        .execute(&mut *tx)
        .await
        .map_err(map_error)?;
        if let Some(event) = enqueue_event {
            insert_outbox_event(&mut tx, &event).await?;
        }
        tx.commit().await.map_err(map_error)?;
        self.get_refund(&refund.tenant_id, &refund.id)
            .await?
            .ok_or_else(|| "PAYMENT_NOT_FOUND: updated refund vanished".into())
    }
}
