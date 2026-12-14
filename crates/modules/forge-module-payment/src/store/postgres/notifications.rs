use super::*;

#[async_trait::async_trait]
impl PaymentNotifications for PgPaymentStore {
    async fn create_notification(
        &self,
        notification: PaymentNotificationRecord,
    ) -> Result<CreateNotificationResult, String> {
        let inserted = sqlx::query(
            r#"INSERT INTO payment_notifications
                 (id, tenant_id, binding_id, attempt_id, provider_event_id,
                  event_type, payload_sha256, sanitized_payload_json, status,
                  error_code, error_message, verified_at, processed_at, created_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,
                       CASE WHEN $12::bigint IS NULL THEN NULL ELSE to_timestamp($12) END,
                       CASE WHEN $13::bigint IS NULL THEN NULL ELSE to_timestamp($13) END,
                       to_timestamp($14))
               ON CONFLICT (binding_id, provider_event_id) DO NOTHING"#,
        )
        .bind(notification.id.as_str())
        .bind(&notification.tenant_id)
        .bind(notification.binding_id.as_str())
        .bind(
            notification
                .attempt_id
                .as_ref()
                .map(PaymentAttemptId::as_str),
        )
        .bind(&notification.provider_event_id)
        .bind(&notification.event_type)
        .bind(&notification.payload_sha256)
        .bind(&notification.sanitized_payload_json)
        .bind(notification.status.as_str())
        .bind(&notification.error_code)
        .bind(&notification.error_message)
        .bind(notification.verified_at_unix.map(|value| value as i64))
        .bind(notification.processed_at_unix.map(|value| value as i64))
        .bind(notification.created_at_unix as i64)
        .execute(self.db.pool())
        .await
        .map_err(map_error)?
        .rows_affected()
            > 0;
        if inserted {
            return Ok(CreateNotificationResult::Created(notification));
        }
        let query =
            format!("{NOTIFICATION_SELECT} WHERE binding_id = $1 AND provider_event_id = $2");
        let row = sqlx::query(sqlx::AssertSqlSafe(query))
            .bind(notification.binding_id.as_str())
            .bind(&notification.provider_event_id)
            .fetch_one(self.db.pool())
            .await
            .map_err(map_error)?;
        Ok(CreateNotificationResult::Duplicate(notification_from_row(
            row,
        )?))
    }

    async fn get_notification_by_id(
        &self,
        tenant_id: &str,
        notification_id: &PaymentNotificationId,
    ) -> Result<Option<PaymentNotificationRecord>, String> {
        let query = format!("{NOTIFICATION_SELECT} WHERE tenant_id = $1 AND id = $2");
        let row = sqlx::query(sqlx::AssertSqlSafe(query))
            .bind(tenant_id)
            .bind(notification_id.as_str())
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_error)?;
        row.map(notification_from_row).transpose()
    }

    async fn list_notifications(
        &self,
        tenant_id: &str,
        offset: u64,
        limit: u64,
    ) -> Result<(Vec<PaymentNotificationRecord>, u64), String> {
        let (total,): (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM payment_notifications WHERE tenant_id = $1")
                .bind(tenant_id)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_error)?;
        let query = format!(
            "{NOTIFICATION_SELECT} WHERE tenant_id = $1 ORDER BY created_at DESC LIMIT $2 OFFSET $3"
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
                .map(notification_from_row)
                .collect::<Result<Vec<_>, _>>()?,
            total.max(0) as u64,
        ))
    }

    async fn apply_notification(
        &self,
        notification: PaymentNotificationRecord,
        transition: Option<AttemptTransition>,
        settlement_event: Option<EventEnvelope>,
        enqueue_event: Option<EventEnvelope>,
    ) -> Result<CreateNotificationResult, String> {
        let mut tx = self.db.pool().begin().await.map_err(map_error)?;
        let inserted = sqlx::query(
            r#"INSERT INTO payment_notifications
                 (id, tenant_id, binding_id, attempt_id, provider_event_id,
                  event_type, payload_sha256, sanitized_payload_json, status,
                  error_code, error_message, verified_at, processed_at, created_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,
                       CASE WHEN $12::bigint IS NULL THEN NULL ELSE to_timestamp($12) END,
                       CASE WHEN $13::bigint IS NULL THEN NULL ELSE to_timestamp($13) END,
                       to_timestamp($14))
               ON CONFLICT (binding_id, provider_event_id) DO NOTHING"#,
        )
        .bind(notification.id.as_str())
        .bind(&notification.tenant_id)
        .bind(notification.binding_id.as_str())
        .bind(
            notification
                .attempt_id
                .as_ref()
                .map(PaymentAttemptId::as_str),
        )
        .bind(&notification.provider_event_id)
        .bind(&notification.event_type)
        .bind(&notification.payload_sha256)
        .bind(&notification.sanitized_payload_json)
        .bind(notification.status.as_str())
        .bind(&notification.error_code)
        .bind(&notification.error_message)
        .bind(notification.verified_at_unix.map(|value| value as i64))
        .bind(notification.processed_at_unix.map(|value| value as i64))
        .bind(notification.created_at_unix as i64)
        .execute(&mut *tx)
        .await
        .map_err(map_error)?
        .rows_affected()
            > 0;
        if !inserted {
            tx.rollback().await.map_err(map_error)?;
            let query =
                format!("{NOTIFICATION_SELECT} WHERE binding_id = $1 AND provider_event_id = $2");
            let row = sqlx::query(sqlx::AssertSqlSafe(query))
                .bind(notification.binding_id.as_str())
                .bind(&notification.provider_event_id)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_error)?;
            return Ok(CreateNotificationResult::Duplicate(notification_from_row(
                row,
            )?));
        }
        if let Some(transition) = transition {
            let updated = sqlx::query(
                r#"UPDATE payment_attempts
                      SET status = $4,
                          updated_at = to_timestamp($5),
                          paid_at = CASE WHEN $6::bigint IS NULL THEN paid_at
                                         ELSE to_timestamp($6) END
                    WHERE tenant_id = $1 AND id = $2 AND status = $3"#,
            )
            .bind(&notification.tenant_id)
            .bind(transition.attempt_id.as_str())
            .bind(transition.expected.as_str())
            .bind(transition.next.as_str())
            .bind(transition.updated_at_unix as i64)
            .bind(transition.paid_at_unix.map(|value| value as i64))
            .execute(&mut *tx)
            .await
            .map_err(map_error)?;
            if updated.rows_affected() == 0 {
                tx.rollback().await.map_err(map_error)?;
                return Err("PAYMENT_STATE_CONFLICT: callback expected state mismatch".into());
            }
        }
        if let Some(event) = settlement_event {
            insert_outbox_event(&mut tx, &event).await?;
        }
        if let Some(event) = enqueue_event {
            insert_outbox_event(&mut tx, &event).await?;
        }
        tx.commit().await.map_err(map_error)?;
        Ok(CreateNotificationResult::Created(notification))
    }
}
