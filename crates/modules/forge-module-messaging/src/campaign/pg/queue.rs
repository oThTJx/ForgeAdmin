use super::*;

impl CampaignDeliveryQueue for PgCampaignStore {
        fn save_delivery<'a>(&'a self, row: DeliveryRecord) -> CampaignFuture<'a, ()> {
            Box::pin(async move {
                sqlx::query(
                    "INSERT INTO messaging_deliveries
                       (id, campaign_id, notification_id, user_id, recipient_kind, channel, address,
                        status, error, attempts, updated_at, title, body, payload_json,
                        provider, provider_message_id, error_class, next_attempt_at, lease_until)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19)
                     ON CONFLICT (id) DO UPDATE SET
                       campaign_id = EXCLUDED.campaign_id,
                       notification_id = EXCLUDED.notification_id,
                       user_id = EXCLUDED.user_id,
                       recipient_kind = EXCLUDED.recipient_kind,
                       channel = EXCLUDED.channel,
                       address = EXCLUDED.address,
                       status = EXCLUDED.status,
                       error = EXCLUDED.error,
                       attempts = EXCLUDED.attempts,
                       updated_at = EXCLUDED.updated_at,
                       title = EXCLUDED.title,
                       body = EXCLUDED.body,
                       payload_json = EXCLUDED.payload_json,
                       provider = EXCLUDED.provider,
                       provider_message_id = EXCLUDED.provider_message_id,
                       error_class = EXCLUDED.error_class,
                       next_attempt_at = EXCLUDED.next_attempt_at,
                       lease_until = EXCLUDED.lease_until",
                )
                .bind(&row.id)
                .bind(&row.campaign_id)
                .bind(&row.notification_id)
                .bind(&row.user_id)
                .bind(&row.recipient_kind)
                .bind(&row.channel)
                .bind(&row.address)
                .bind(&row.status)
                .bind(&row.error)
                .bind(row.attempts as i32)
                .bind(row.updated_at_unix as i64)
                .bind(&row.title)
                .bind(&row.body)
                .bind(&row.payload_json)
                .bind(&row.provider)
                .bind(&row.provider_message_id)
                .bind(&row.error_class)
                .bind(row.next_attempt_at.map(|v| v as i64))
                .bind(row.lease_until.map(|v| v as i64))
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(())
            })
        }

        fn get_delivery<'a>(&'a self, id: &'a str) -> CampaignFuture<'a, Option<DeliveryRecord>> {
            Box::pin(async move {
                let sql = format!("{DEL_SELECT} WHERE id = $1");
                let row = sqlx::query_as::<_, DelRow>(sqlx::AssertSqlSafe(sql))
                    .bind(id)
                    .fetch_optional(self.db.pool())
                    .await
                    .map_err(map_sqlx)?;
                Ok(row.map(map_del_row))
            })
        }

        fn update_delivery_status<'a>(
            &'a self,
            id: &'a str,
            status: &'a str,
            error: Option<String>,
            attempts: u32,
            now: u64,
        ) -> CampaignFuture<'a, ()> {
            Box::pin(async move {
                sqlx::query(
                    "UPDATE messaging_deliveries
                     SET status = $2, error = $3, attempts = $4, updated_at = $5
                     WHERE id = $1",
                )
                .bind(id)
                .bind(status)
                .bind(error)
                .bind(attempts as i32)
                .bind(now as i64)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(())
            })
        }

        fn list_deliveries<'a>(
            &'a self,
            filter: DeliveryListFilter,
        ) -> CampaignFuture<'a, (Vec<DeliveryRecord>, u64)> {
            Box::pin(async move {
                let (total,): (i64,) = sqlx::query_as(
                    "SELECT COUNT(*) FROM messaging_deliveries
                     WHERE ($1::text IS NULL OR campaign_id = $1)
                       AND ($2::text IS NULL OR status = $2)
                       AND ($3::text IS NULL OR EXISTS (
                         SELECT 1 FROM messaging_campaigns c
                         WHERE c.id = messaging_deliveries.campaign_id
                           AND c.audience_json->>'_tenant' = $3
                       ))",
                )
                .bind(&filter.campaign_id)
                .bind(&filter.status)
                .bind(&filter.tenant_id)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                let sql = format!(
                    "{DEL_SELECT}
                     WHERE ($1::text IS NULL OR campaign_id = $1)
                       AND ($2::text IS NULL OR status = $2)
                       AND ($3::text IS NULL OR EXISTS (
                         SELECT 1 FROM messaging_campaigns c
                         WHERE c.id = messaging_deliveries.campaign_id
                           AND c.audience_json->>'_tenant' = $3
                       ))
                     ORDER BY updated_at DESC
                     LIMIT $4 OFFSET $5"
                );
                let rows = sqlx::query_as::<_, DelRow>(sqlx::AssertSqlSafe(sql))
                    .bind(&filter.campaign_id)
                    .bind(&filter.status)
                    .bind(&filter.tenant_id)
                    .bind(filter.limit as i64)
                    .bind(filter.offset as i64)
                    .fetch_all(self.db.pool())
                    .await
                    .map_err(map_sqlx)?;
                Ok((
                    rows.into_iter().map(map_del_row).collect(),
                    total.max(0) as u64,
                ))
            })
        }

        fn claim_failed_delivery<'a>(
            &'a self,
            id: &'a str,
            address: &'a str,
            now: u64,
        ) -> CampaignFuture<'a, bool> {
            Box::pin(async move {
                let result = sqlx::query(
                    "UPDATE messaging_deliveries
                     SET status = 'pending', error = NULL, address = $2, updated_at = $3
                     WHERE id = $1 AND status = 'failed'",
                )
                .bind(id)
                .bind(address)
                .bind(now as i64)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(result.rows_affected() > 0)
            })
        }

        fn list_failed_deliveries<'a>(
            &'a self,
            campaign_id: Option<&'a str>,
            limit: u64,
        ) -> CampaignFuture<'a, Vec<DeliveryRecord>> {
            Box::pin(async move {
                let sql = format!(
                    "{DEL_SELECT}
                     WHERE ($1::text IS NULL OR campaign_id = $1) AND status = 'failed'
                     ORDER BY updated_at DESC
                     LIMIT $2"
                );
                let rows = sqlx::query_as::<_, DelRow>(sqlx::AssertSqlSafe(sql))
                    .bind(campaign_id)
                    .bind(limit as i64)
                    .fetch_all(self.db.pool())
                    .await
                    .map_err(map_sqlx)?;
                Ok(rows.into_iter().map(map_del_row).collect())
            })
        }

        fn insert_delivery_if_absent<'a>(
            &'a self,
            row: DeliveryRecord,
        ) -> CampaignFuture<'a, bool> {
            Box::pin(async move {
                let result = sqlx::query(
                    "INSERT INTO messaging_deliveries
                       (id, campaign_id, notification_id, user_id, recipient_kind, channel, address,
                        status, error, attempts, updated_at, title, body, payload_json,
                        provider, provider_message_id, error_class, next_attempt_at, lease_until)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19)
                     ON CONFLICT DO NOTHING",
                )
                .bind(&row.id)
                .bind(&row.campaign_id)
                .bind(&row.notification_id)
                .bind(&row.user_id)
                .bind(&row.recipient_kind)
                .bind(&row.channel)
                .bind(&row.address)
                .bind(&row.status)
                .bind(&row.error)
                .bind(row.attempts as i32)
                .bind(row.updated_at_unix as i64)
                .bind(&row.title)
                .bind(&row.body)
                .bind(&row.payload_json)
                .bind(&row.provider)
                .bind(&row.provider_message_id)
                .bind(&row.error_class)
                .bind(row.next_attempt_at.map(|v| v as i64))
                .bind(row.lease_until.map(|v| v as i64))
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(result.rows_affected() > 0)
            })
        }

        fn claim_delivery<'a>(
            &'a self,
            id: &'a str,
            now: u64,
            lease_secs: u64,
        ) -> CampaignFuture<'a, bool> {
            Box::pin(async move {
                let lease_until = now.saturating_add(lease_secs) as i64;
                let result = sqlx::query(
                    "UPDATE messaging_deliveries
                     SET status = 'sending',
                         lease_until = $2,
                         updated_at = $3
                     WHERE id = $1
                       AND (
                         status = 'pending'
                         OR (status = 'sending' AND (lease_until IS NULL OR lease_until < $3))
                       )",
                )
                .bind(id)
                .bind(lease_until)
                .bind(now as i64)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(result.rows_affected() > 0)
            })
        }

        fn finish_delivery<'a>(
            &'a self,
            id: &'a str,
            status: &'a str,
            error_class: Option<String>,
            provider: Option<String>,
            provider_message_id: Option<String>,
            attempts: u32,
            now: u64,
        ) -> CampaignFuture<'a, ()> {
            Box::pin(async move {
                sqlx::query(
                    "UPDATE messaging_deliveries
                     SET status = $2,
                         error_class = $3,
                         provider = $4,
                         provider_message_id = $5,
                         attempts = $6,
                         updated_at = $7,
                         lease_until = NULL,
                         next_attempt_at = NULL
                     WHERE id = $1",
                )
                .bind(id)
                .bind(status)
                .bind(error_class)
                .bind(provider)
                .bind(provider_message_id)
                .bind(attempts as i32)
                .bind(now as i64)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(())
            })
        }

        fn defer_delivery<'a>(
            &'a self,
            id: &'a str,
            next_attempt_at: u64,
            error_class: Option<String>,
            attempts: u32,
            now: u64,
        ) -> CampaignFuture<'a, ()> {
            Box::pin(async move {
                sqlx::query(
                    "UPDATE messaging_deliveries
                     SET status = 'pending',
                         next_attempt_at = $2,
                         error_class = $3,
                         attempts = $4,
                         updated_at = $5,
                         lease_until = NULL
                     WHERE id = $1",
                )
                .bind(id)
                .bind(next_attempt_at as i64)
                .bind(error_class)
                .bind(attempts as i32)
                .bind(now as i64)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(())
            })
        }

        fn reset_expired_leases<'a>(&'a self, now: u64) -> CampaignFuture<'a, u64> {
            Box::pin(async move {
                let result = sqlx::query(
                    "UPDATE messaging_deliveries
                     SET status = 'uncertain',
                         error_class = 'unknown',
                         lease_until = NULL,
                         updated_at = $1
                     WHERE status = 'sending'
                       AND lease_until IS NOT NULL
                       AND lease_until < $1",
                )
                .bind(now as i64)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(result.rows_affected())
            })
        }

        fn list_due_pending<'a>(
            &'a self,
            now: u64,
            limit: u64,
        ) -> CampaignFuture<'a, Vec<DeliveryRecord>> {
            Box::pin(async move {
                let sql = format!(
                    "{DEL_SELECT}
                     WHERE status = 'pending'
                       AND attempts < 5
                       AND (next_attempt_at IS NULL OR next_attempt_at <= $1)
                     ORDER BY updated_at ASC
                     LIMIT $2"
                );
                let rows = sqlx::query_as::<_, DelRow>(sqlx::AssertSqlSafe(sql))
                    .bind(now as i64)
                    .bind(limit as i64)
                    .fetch_all(self.db.pool())
                    .await
                    .map_err(map_sqlx)?;
                Ok(rows.into_iter().map(map_del_row).collect())
            })
        }

        fn claim_retryable_delivery<'a>(
            &'a self,
            id: &'a str,
            address: &'a str,
            now: u64,
        ) -> CampaignFuture<'a, bool> {
            Box::pin(async move {
                let result = sqlx::query(
                    "UPDATE messaging_deliveries
                     SET status = 'pending',
                         attempts = 0,
                         error = NULL,
                         error_class = NULL,
                         next_attempt_at = NULL,
                         lease_until = NULL,
                         address = $2,
                         updated_at = $3
                     WHERE id = $1 AND status IN ('failed', 'uncertain')",
                )
                .bind(id)
                .bind(address)
                .bind(now as i64)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(result.rows_affected() > 0)
            })
        }
}
