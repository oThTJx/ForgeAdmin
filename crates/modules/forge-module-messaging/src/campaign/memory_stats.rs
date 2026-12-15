use super::*;

impl CampaignDeliveryStats for MemoryCampaignStore {
    fn delivery_stats<'a>(
        &'a self,
        tenant_id: Option<&'a str>,
        campaign_id: Option<&'a str>,
    ) -> CampaignFuture<'a, DeliveryStats> {
        let mut stats = DeliveryStats::default();
        for d in self
            .deliveries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|d| tenant_id.is_none_or(|tenant| d.tenant_id == tenant))
            .filter(|d| {
                campaign_id
                    .map(|cid| d.campaign_id.as_deref() == Some(cid))
                    .unwrap_or(true)
            })
        {
            stats.record(&d.status);
        }
        Box::pin(async move { Ok(stats) })
    }

    fn delivery_stats_for<'a>(
        &'a self,
        campaign_ids: &'a [String],
    ) -> CampaignFuture<'a, BTreeMap<String, DeliveryStats>> {
        let mut out: BTreeMap<String, DeliveryStats> = campaign_ids
            .iter()
            .cloned()
            .map(|id| (id, DeliveryStats::default()))
            .collect();
        let guard = self.deliveries.lock().unwrap_or_else(|e| e.into_inner());
        for d in guard.iter() {
            let Some(cid) = d.campaign_id.as_deref() else {
                continue;
            };
            if let Some(stats) = out.get_mut(cid) {
                stats.record(&d.status);
            }
        }
        Box::pin(async move { Ok(out) })
    }
}
