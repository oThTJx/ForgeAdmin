use super::*;
use forge_kernel::core::TenantId;

impl RecipientSnapshotStore for PgRecipientSnapshotStore {
    fn insert_many<'a>(
        &'a self,
        tenant: &'a TenantId,
        campaign_id: &'a str,
        kind: RecipientKind,
        user_ids: &'a [String],
    ) -> CampaignFuture<'a, u64> {
        Box::pin(async move {
            let mut inserted = 0u64;
            for user_id in user_ids {
                let result = sqlx::query(
                    "INSERT INTO messaging_campaign_recipients
                           (tenant_id, campaign_id, recipient_kind, user_id)
                         VALUES ($1, $2, $3, $4)
                         ON CONFLICT DO NOTHING",
                )
                .bind(tenant.as_str())
                .bind(campaign_id)
                .bind(kind.as_str())
                .bind(user_id)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                inserted += result.rows_affected();
            }
            Ok(inserted)
        })
    }

    fn page_after<'a>(
        &'a self,
        tenant: &'a TenantId,
        campaign_id: &'a str,
        kind: RecipientKind,
        after_user_id: &'a str,
        limit: u64,
    ) -> CampaignFuture<'a, Vec<String>> {
        Box::pin(async move {
            let rows: Vec<(String,)> = sqlx::query_as(
                "SELECT user_id FROM messaging_campaign_recipients
                     WHERE tenant_id = $1 AND campaign_id = $2 AND recipient_kind = $3
                       AND user_id > $4
                     ORDER BY user_id
                     LIMIT $5",
            )
            .bind(tenant.as_str())
            .bind(campaign_id)
            .bind(kind.as_str())
            .bind(after_user_id)
            .bind(limit as i64)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            Ok(rows.into_iter().map(|row| row.0).collect())
        })
    }

    fn is_empty<'a>(
        &'a self,
        tenant: &'a TenantId,
        campaign_id: &'a str,
        kind: RecipientKind,
    ) -> CampaignFuture<'a, bool> {
        Box::pin(async move {
            let (count,): (i64,) = sqlx::query_as(
                "SELECT COUNT(*) FROM messaging_campaign_recipients
                     WHERE tenant_id = $1 AND campaign_id = $2 AND recipient_kind = $3",
            )
            .bind(tenant.as_str())
            .bind(campaign_id)
            .bind(kind.as_str())
            .fetch_one(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            Ok(count == 0)
        })
    }
}
