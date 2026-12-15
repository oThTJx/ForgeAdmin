use super::*;

impl CampaignCatalogStore for PgCampaignStore {
        fn save_campaign<'a>(&'a self, row: CampaignRecord) -> CampaignFuture<'a, ()> {
            Box::pin(async move {
                sqlx::query(
                    "INSERT INTO messaging_campaigns
                       (id, tenant_id, title, body, level, link, audience_kind, audience_json,
                        channels_json, status, created_by, created_at, sent_at, recipient_kind,
                        idempotency_key, category, locale, fanout_cursor, snapshot_frozen,
                        fanout_attempts, fanout_updated_at, sms_template_key, sms_params_json)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,$23)
                     ON CONFLICT (id) DO UPDATE SET
                       title = EXCLUDED.title,
                       body = EXCLUDED.body,
                       level = EXCLUDED.level,
                       link = EXCLUDED.link,
                       audience_kind = EXCLUDED.audience_kind,
                       audience_json = EXCLUDED.audience_json,
                       channels_json = EXCLUDED.channels_json,
                       status = EXCLUDED.status,
                       sent_at = EXCLUDED.sent_at,
                       recipient_kind = EXCLUDED.recipient_kind,
                       category = EXCLUDED.category,
                       locale = EXCLUDED.locale,
                       fanout_cursor = EXCLUDED.fanout_cursor,
                       snapshot_frozen = EXCLUDED.snapshot_frozen,
                       fanout_attempts = EXCLUDED.fanout_attempts,
                       fanout_updated_at = EXCLUDED.fanout_updated_at,
                       sms_template_key = EXCLUDED.sms_template_key,
                       sms_params_json = EXCLUDED.sms_params_json,
                       idempotency_key = COALESCE(EXCLUDED.idempotency_key, messaging_campaigns.idempotency_key)",
                )
                .bind(&row.id)
                .bind(&row.tenant_id)
                .bind(&row.title)
                .bind(&row.body)
                .bind(&row.level)
                .bind(&row.link)
                .bind(&row.audience_kind)
                .bind(&row.audience_json)
                .bind(&row.channels_json)
                .bind(&row.status)
                .bind(&row.created_by)
                .bind(row.created_at_unix as i64)
                .bind(row.sent_at_unix.map(|v| v as i64))
                .bind(&row.recipient_kind)
                .bind(&row.idempotency_key)
                .bind(&row.category)
                .bind(&row.locale)
                .bind(&row.fanout_cursor)
                .bind(row.snapshot_frozen)
                .bind(row.fanout_attempts as i32)
                .bind(row.fanout_updated_at.map(|v| v as i64))
                .bind(&row.sms_template_key)
                .bind(&row.sms_params_json)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(())
            })
        }

        fn get_campaign<'a>(&'a self, id: &'a str) -> CampaignFuture<'a, Option<CampaignRecord>> {
            Box::pin(async move {
                let sql = format!("{CAMP_SELECT} WHERE id = $1");
                let row = sqlx::query_as::<_, CampRow>(sqlx::AssertSqlSafe(sql))
                    .bind(id)
                    .fetch_optional(self.db.pool())
                    .await
                    .map_err(map_sqlx)?;
                Ok(row.map(map_camp_row))
            })
        }

        fn get_by_idempotency_key<'a>(
            &'a self,
            key: &'a str,
        ) -> CampaignFuture<'a, Option<CampaignRecord>> {
            Box::pin(async move {
                let sql = format!("{CAMP_SELECT} WHERE idempotency_key = $1");
                let row = sqlx::query_as::<_, CampRow>(sqlx::AssertSqlSafe(sql))
                    .bind(key)
                    .fetch_optional(self.db.pool())
                    .await
                    .map_err(map_sqlx)?;
                Ok(row.map(map_camp_row))
            })
        }

        fn list_campaigns<'a>(
            &'a self,
            filter: CampaignListFilter,
        ) -> CampaignFuture<'a, (Vec<CampaignRecord>, u64)> {
            Box::pin(async move {
                let pattern = filter
                    .q
                    .as_deref()
                    .map(|q| format!("%{}%", escape_like_pattern(q)));
                let (total,): (i64,) = sqlx::query_as(
                    "SELECT COUNT(*) FROM messaging_campaigns
                     WHERE ($1::text IS NULL OR status = $1)
                       AND ($2::text IS NULL
                            OR title ILIKE $2 ESCAPE '\\'
                            OR body ILIKE $2 ESCAPE '\\')
                       AND ($3::text IS NULL OR tenant_id = $3)",
                )
                .bind(&filter.status)
                .bind(&pattern)
                .bind(&filter.tenant_id)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                let sql = format!(
                    "{CAMP_SELECT}
                     WHERE ($1::text IS NULL OR status = $1)
                       AND ($2::text IS NULL
                            OR title ILIKE $2 ESCAPE '\\'
                            OR body ILIKE $2 ESCAPE '\\')
                       AND ($3::text IS NULL OR tenant_id = $3)
                     ORDER BY created_at DESC
                     LIMIT $4 OFFSET $5"
                );
                let rows = sqlx::query_as::<_, CampRow>(sqlx::AssertSqlSafe(sql))
                    .bind(&filter.status)
                    .bind(&pattern)
                    .bind(&filter.tenant_id)
                    .bind(filter.limit as i64)
                    .bind(filter.offset as i64)
                    .fetch_all(self.db.pool())
                    .await
                    .map_err(map_sqlx)?;
                Ok((
                    rows.into_iter().map(map_camp_row).collect(),
                    total.max(0) as u64,
                ))
            })
        }
}
