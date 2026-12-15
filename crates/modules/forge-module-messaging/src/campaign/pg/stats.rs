use super::*;

impl CampaignDeliveryStats for PgCampaignStore {
        fn delivery_stats<'a>(
            &'a self,
            tenant_id: Option<&'a str>,
            campaign_id: Option<&'a str>,
        ) -> CampaignFuture<'a, DeliveryStats> {
            Box::pin(async move {
                let (total, pending, sending, sent, failed, skipped, uncertain): (
                    i64,
                    i64,
                    i64,
                    i64,
                    i64,
                    i64,
                    i64,
                ) = sqlx::query_as(
                    "SELECT COUNT(*),
                                COUNT(*) FILTER (WHERE status IN ('pending', 'queued')),
                                COUNT(*) FILTER (WHERE status = 'sending'),
                                COUNT(*) FILTER (WHERE status = 'sent'),
                                COUNT(*) FILTER (WHERE status = 'failed'),
                                COUNT(*) FILTER (WHERE status = 'skipped'),
                                COUNT(*) FILTER (WHERE status = 'uncertain')
                         FROM messaging_deliveries
                         WHERE ($1::text IS NULL OR campaign_id = $1)
                           AND ($2::text IS NULL OR tenant_id = $2)",
                )
                .bind(campaign_id)
                .bind(tenant_id)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(DeliveryStats {
                    total: total.max(0) as u64,
                    pending: pending.max(0) as u64,
                    sending: sending.max(0) as u64,
                    sent: sent.max(0) as u64,
                    failed: failed.max(0) as u64,
                    skipped: skipped.max(0) as u64,
                    uncertain: uncertain.max(0) as u64,
                })
            })
        }

        fn delivery_stats_for<'a>(
            &'a self,
            campaign_ids: &'a [String],
        ) -> CampaignFuture<'a, BTreeMap<String, DeliveryStats>> {
            Box::pin(async move {
                let mut out: BTreeMap<String, DeliveryStats> = campaign_ids
                    .iter()
                    .cloned()
                    .map(|id| (id, DeliveryStats::default()))
                    .collect();
                if campaign_ids.is_empty() {
                    return Ok(out);
                }
                let rows: Vec<super::super::CampaignDeliveryCountsRow> = sqlx::query_as(
                    "SELECT campaign_id,
                            COUNT(*),
                            COUNT(*) FILTER (WHERE status IN ('pending', 'queued')),
                            COUNT(*) FILTER (WHERE status = 'sending'),
                            COUNT(*) FILTER (WHERE status = 'sent'),
                            COUNT(*) FILTER (WHERE status = 'failed'),
                            COUNT(*) FILTER (WHERE status = 'skipped'),
                            COUNT(*) FILTER (WHERE status = 'uncertain')
                     FROM messaging_deliveries
                     WHERE campaign_id = ANY($1)
                     GROUP BY campaign_id",
                )
                .bind(campaign_ids)
                .fetch_all(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                for (id, total, pending, sending, sent, failed, skipped, uncertain) in rows {
                    out.insert(
                        id,
                        DeliveryStats {
                            total: total.max(0) as u64,
                            pending: pending.max(0) as u64,
                            sending: sending.max(0) as u64,
                            sent: sent.max(0) as u64,
                            failed: failed.max(0) as u64,
                            skipped: skipped.max(0) as u64,
                            uncertain: uncertain.max(0) as u64,
                        },
                    );
                }
                Ok(out)
            })
        }
}
