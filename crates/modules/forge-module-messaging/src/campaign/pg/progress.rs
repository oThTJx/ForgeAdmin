use super::*;

impl CampaignProgressStore for PgCampaignStore {
        fn list_stalled_campaigns<'a>(
            &'a self,
            now: u64,
            stall_secs: u64,
        ) -> CampaignFuture<'a, Vec<CampaignRecord>> {
            Box::pin(async move {
                let cutoff = now.saturating_sub(stall_secs) as i64;
                let sql = format!(
                    "{CAMP_SELECT}
                     WHERE status IN ('queued', 'sending')
                       AND (fanout_updated_at IS NULL OR fanout_updated_at < $1)
                     ORDER BY created_at ASC"
                );
                let rows = sqlx::query_as::<_, CampRow>(sqlx::AssertSqlSafe(sql))
                    .bind(cutoff)
                    .fetch_all(self.db.pool())
                    .await
                    .map_err(map_sqlx)?;
                Ok(rows.into_iter().map(map_camp_row).collect())
            })
        }

        fn save_fanout_progress<'a>(
            &'a self,
            campaign_id: &'a str,
            cursor: Option<String>,
            fanout_updated_at: u64,
            fanout_attempts: u32,
        ) -> CampaignFuture<'a, ()> {
            Box::pin(async move {
                sqlx::query(
                    "UPDATE messaging_campaigns
                     SET fanout_cursor = $2,
                         fanout_updated_at = $3,
                         fanout_attempts = $4
                     WHERE id = $1",
                )
                .bind(campaign_id)
                .bind(cursor)
                .bind(fanout_updated_at as i64)
                .bind(fanout_attempts as i32)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(())
            })
        }
}
