use super::*;

#[async_trait::async_trait]
impl PaymentAttempts for PgPaymentStore {
    async fn create_attempt(
        &self,
        attempt: PaymentAttemptRecord,
    ) -> Result<CreateAttemptResult, String> {
        let inserted = sqlx::query(
            r#"INSERT INTO payment_attempts
                 (id, tenant_id, method_id, provider, scene, binding_id,
                  application_id, merchant_credential_id, merchant_key_version_id,
                  config_version, source, payable_id, out_trade_no, amount_minor,
                  currency, status, idempotency_key, request_sha256,
                  client_action_json, expires_at, created_at, updated_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,
                       $17,$18,$19,
                       CASE WHEN $20::bigint IS NULL THEN NULL
                            ELSE to_timestamp($20) END,
                       to_timestamp($21),to_timestamp($21))
               ON CONFLICT DO NOTHING"#,
        )
        .bind(attempt.id.as_str())
        .bind(&attempt.tenant_id)
        .bind(attempt.method_id.as_str())
        .bind(attempt.provider.as_str())
        .bind(attempt.scene.as_str())
        .bind(attempt.binding_id.as_str())
        .bind(&attempt.application_id)
        .bind(&attempt.merchant_credential_id)
        .bind(&attempt.merchant_key_version_id)
        .bind(attempt.config_version as i64)
        .bind(&attempt.source)
        .bind(&attempt.payable_id)
        .bind(&attempt.out_trade_no)
        .bind(attempt.amount_minor)
        .bind(&attempt.currency)
        .bind(attempt.status.as_str())
        .bind(&attempt.idempotency_key)
        .bind(&attempt.request_sha256)
        .bind(&attempt.client_action_json)
        .bind(attempt.expires_at_unix.map(|value| value as i64))
        .bind(attempt.created_at_unix as i64)
        .execute(self.db.pool())
        .await
        .map_err(map_error)?
        .rows_affected()
            > 0;
        if inserted {
            return Ok(CreateAttemptResult::Created(attempt));
        }
        // Idempotent replay for the same (payable, idempotency key).
        let query = format!(
            "{ATTEMPT_SELECT} WHERE tenant_id = $1 AND source = $2 \
             AND payable_id = $3 AND idempotency_key = $4"
        );
        let row = sqlx::query(sqlx::AssertSqlSafe(query))
            .bind(&attempt.tenant_id)
            .bind(&attempt.source)
            .bind(&attempt.payable_id)
            .bind(&attempt.idempotency_key)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_error)?;
        if let Some(row) = row {
            let existing = attempt_from_row(row)?;
            if existing.request_sha256 != attempt.request_sha256 {
                return Err("PAYMENT_IDEMPOTENCY_CONFLICT: request differs".into());
            }
            return Ok(CreateAttemptResult::Existing(existing));
        }
        // A different idempotency key for a payable that already has a live
        // attempt reuses that attempt (backed by the partial unique index).
        let query = format!(
            "{ATTEMPT_SELECT} WHERE tenant_id = $1 AND source = $2 AND payable_id = $3 \
             AND status IN ('created', 'submitting', 'pending', 'unknown') \
             ORDER BY created_at DESC LIMIT 1"
        );
        let row = sqlx::query(sqlx::AssertSqlSafe(query))
            .bind(&attempt.tenant_id)
            .bind(&attempt.source)
            .bind(&attempt.payable_id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_error)?;
        if let Some(row) = row {
            return Ok(CreateAttemptResult::Existing(attempt_from_row(row)?));
        }
        Err("PAYMENT_ATTEMPT_CONFLICT: conflicting attempt was not found".into())
    }

    async fn get_attempt(
        &self,
        tenant_id: &str,
        attempt_id: &PaymentAttemptId,
    ) -> Result<Option<PaymentAttemptRecord>, String> {
        let query = format!("{ATTEMPT_SELECT} WHERE tenant_id = $1 AND id = $2");
        let row = sqlx::query(sqlx::AssertSqlSafe(query))
            .bind(tenant_id)
            .bind(attempt_id.as_str())
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_error)?;
        row.map(attempt_from_row).transpose()
    }

    async fn list_attempts(
        &self,
        tenant_id: &str,
        offset: u64,
        limit: u64,
    ) -> Result<(Vec<PaymentAttemptRecord>, u64), String> {
        let (total,): (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM payment_attempts WHERE tenant_id = $1")
                .bind(tenant_id)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_error)?;
        let query = format!(
            "{ATTEMPT_SELECT} WHERE tenant_id = $1 ORDER BY created_at DESC LIMIT $2 OFFSET $3"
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
                .map(attempt_from_row)
                .collect::<Result<Vec<_>, _>>()?,
            total.max(0) as u64,
        ))
    }

    async fn list_stale_submitting_attempts(
        &self,
        cutoff_unix: u64,
        limit: u64,
    ) -> Result<Vec<PaymentAttemptRecord>, String> {
        let query = format!(
            "{ATTEMPT_SELECT} WHERE status IN ('submitting', 'unknown') \
             AND updated_at <= to_timestamp($1) \
             ORDER BY updated_at, id LIMIT $2"
        );
        let rows = sqlx::query(sqlx::AssertSqlSafe(query))
            .bind(cutoff_unix as i64)
            .bind(limit as i64)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_error)?;
        rows.into_iter().map(attempt_from_row).collect()
    }

    async fn list_expirable_attempts(
        &self,
        cutoff_unix: u64,
        limit: u64,
    ) -> Result<Vec<PaymentAttemptRecord>, String> {
        let query = format!(
            "{ATTEMPT_SELECT} WHERE status IN ('submitting','pending','unknown') \
             AND expires_at IS NOT NULL \
             AND expires_at <= to_timestamp($1) \
             ORDER BY expires_at, id LIMIT $2"
        );
        let rows = sqlx::query(sqlx::AssertSqlSafe(query))
            .bind(cutoff_unix as i64)
            .bind(limit as i64)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_error)?;
        rows.into_iter().map(attempt_from_row).collect()
    }

    async fn get_attempt_by_out_trade_no(
        &self,
        tenant_id: &str,
        out_trade_no: &str,
    ) -> Result<Option<PaymentAttemptRecord>, String> {
        let query = format!("{ATTEMPT_SELECT} WHERE tenant_id = $1 AND out_trade_no = $2");
        let row = sqlx::query(sqlx::AssertSqlSafe(query))
            .bind(tenant_id)
            .bind(out_trade_no)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_error)?;
        row.map(attempt_from_row).transpose()
    }

    async fn get_attempt_by_idempotency(
        &self,
        tenant_id: &str,
        source: &str,
        payable_id: &str,
        idempotency_key: &str,
    ) -> Result<Option<PaymentAttemptRecord>, String> {
        let query = format!(
            "{ATTEMPT_SELECT} WHERE tenant_id = $1 AND source = $2 \
             AND payable_id = $3 AND idempotency_key = $4"
        );
        let row = sqlx::query(sqlx::AssertSqlSafe(query))
            .bind(tenant_id)
            .bind(source)
            .bind(payable_id)
            .bind(idempotency_key)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_error)?;
        row.map(attempt_from_row).transpose()
    }

    async fn find_attempt_by_payable(
        &self,
        tenant_id: &str,
        source: &str,
        payable_id: &str,
    ) -> Result<Option<PaymentAttemptRecord>, String> {
        let query = format!(
            "{ATTEMPT_SELECT} WHERE tenant_id = $1 AND source = $2 AND payable_id = $3 \
             ORDER BY created_at DESC LIMIT 1"
        );
        let row = sqlx::query(sqlx::AssertSqlSafe(query))
            .bind(tenant_id)
            .bind(source)
            .bind(payable_id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_error)?;
        row.map(attempt_from_row).transpose()
    }

    async fn transition_attempt(
        &self,
        tenant_id: &str,
        attempt_id: &PaymentAttemptId,
        expected: PaymentAttemptStatus,
        next: PaymentAttemptStatus,
        updated_at_unix: u64,
    ) -> Result<PaymentAttemptRecord, String> {
        let result = sqlx::query(
            "UPDATE payment_attempts
                SET status = $3, updated_at = to_timestamp($4)
              WHERE tenant_id = $1 AND id = $2 AND status = $5",
        )
        .bind(tenant_id)
        .bind(attempt_id.as_str())
        .bind(next.as_str())
        .bind(updated_at_unix as i64)
        .bind(expected.as_str())
        .execute(self.db.pool())
        .await
        .map_err(map_error)?;
        if result.rows_affected() == 0 {
            return Err("PAYMENT_STATE_CONFLICT: expected state did not match".into());
        }
        self.get_attempt(tenant_id, attempt_id)
            .await?
            .ok_or_else(|| "PAYMENT_NOT_FOUND: updated attempt vanished".into())
    }

    async fn terminate_attempt(
        &self,
        tenant_id: &str,
        attempt_id: &PaymentAttemptId,
        expected: PaymentAttemptStatus,
        next: PaymentAttemptStatus,
        failure_code: Option<&str>,
        failure_message: Option<&str>,
        updated_at_unix: u64,
    ) -> Result<PaymentAttemptRecord, String> {
        let result = sqlx::query(
            "UPDATE payment_attempts
                SET status = $3,
                    failure_code = $4,
                    failure_message = $5,
                    updated_at = to_timestamp($6)
              WHERE tenant_id = $1 AND id = $2 AND status = $7",
        )
        .bind(tenant_id)
        .bind(attempt_id.as_str())
        .bind(next.as_str())
        .bind(failure_code)
        .bind(failure_message)
        .bind(updated_at_unix as i64)
        .bind(expected.as_str())
        .execute(self.db.pool())
        .await
        .map_err(map_error)?;
        if result.rows_affected() == 0 {
            return Err("PAYMENT_STATE_CONFLICT: expected state did not match".into());
        }
        self.get_attempt(tenant_id, attempt_id)
            .await?
            .ok_or_else(|| "PAYMENT_NOT_FOUND: updated attempt vanished".into())
    }

    async fn settle_attempt_from_query(
        &self,
        tenant_id: &str,
        transition: AttemptTransition,
        provider_trade_no: &str,
        settlement_event: EventEnvelope,
        enqueue_event: EventEnvelope,
    ) -> Result<PaymentAttemptRecord, String> {
        let mut tx = self.db.pool().begin().await.map_err(map_error)?;
        let updated = sqlx::query(
            r#"UPDATE payment_attempts
                  SET status = $4,
                      provider_trade_no = $5,
                      paid_at = CASE WHEN $6::bigint IS NULL THEN paid_at
                                     ELSE to_timestamp($6) END,
                      updated_at = to_timestamp($7)
                WHERE tenant_id = $1 AND id = $2 AND status = $3"#,
        )
        .bind(tenant_id)
        .bind(transition.attempt_id.as_str())
        .bind(transition.expected.as_str())
        .bind(transition.next.as_str())
        .bind(provider_trade_no)
        .bind(transition.paid_at_unix.map(|value| value as i64))
        .bind(transition.updated_at_unix as i64)
        .execute(&mut *tx)
        .await
        .map_err(map_error)?;
        if updated.rows_affected() == 0 {
            tx.rollback().await.map_err(map_error)?;
            return Err("PAYMENT_STATE_CONFLICT: reconcile expected state mismatch".into());
        }
        insert_outbox_event(&mut tx, &settlement_event).await?;
        insert_outbox_event(&mut tx, &enqueue_event).await?;
        tx.commit().await.map_err(map_error)?;
        self.get_attempt(tenant_id, &transition.attempt_id)
            .await?
            .ok_or_else(|| "PAYMENT_NOT_FOUND: reconciled attempt vanished".into())
    }

    async fn finish_attempt_submission(
        &self,
        tenant_id: &str,
        attempt_id: &PaymentAttemptId,
        next: PaymentAttemptStatus,
        provider_trade_no: Option<&str>,
        action: Option<&PaymentAction>,
        failure_code: Option<&str>,
        failure_message: Option<&str>,
        updated_at_unix: u64,
        enqueue_event: Option<EventEnvelope>,
    ) -> Result<PaymentAttemptRecord, String> {
        let action = action
            .map(serde_json::to_value)
            .transpose()
            .map_err(|error| error.to_string())?;
        let mut tx = self.db.pool().begin().await.map_err(map_error)?;
        let result = sqlx::query(
            r#"UPDATE payment_attempts
                  SET status = $3, provider_trade_no = $4, client_action_json = $5,
                      failure_code = $6, failure_message = $7,
                      updated_at = to_timestamp($8)
                WHERE tenant_id = $1 AND id = $2 AND status = 'submitting'"#,
        )
        .bind(tenant_id)
        .bind(attempt_id.as_str())
        .bind(next.as_str())
        .bind(provider_trade_no)
        .bind(action)
        .bind(failure_code)
        .bind(failure_message)
        .bind(updated_at_unix as i64)
        .execute(&mut *tx)
        .await
        .map_err(map_error)?;
        if result.rows_affected() == 0 {
            tx.rollback().await.map_err(map_error)?;
            return Err("PAYMENT_STATE_CONFLICT: expected submitting".into());
        }
        if let Some(event) = enqueue_event {
            insert_outbox_event(&mut tx, &event).await?;
        }
        tx.commit().await.map_err(map_error)?;
        self.get_attempt(tenant_id, attempt_id)
            .await?
            .ok_or_else(|| "PAYMENT_NOT_FOUND: updated attempt vanished".into())
    }
}
