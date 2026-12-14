use super::*;

impl CampaignCatalogStore for MemoryCampaignStore {
    fn save_campaign<'a>(&'a self, row: CampaignRecord) -> CampaignFuture<'a, ()> {
        let mut g = self.campaigns.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = g.iter_mut().find(|c| c.id == row.id) {
            *existing = row;
        } else {
            g.push(row);
        }
        Box::pin(async { Ok(()) })
    }

    fn get_campaign<'a>(&'a self, id: &'a str) -> CampaignFuture<'a, Option<CampaignRecord>> {
        let found = self
            .campaigns
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|c| c.id == id)
            .cloned();
        Box::pin(async move { Ok(found) })
    }

    fn get_by_idempotency_key<'a>(
        &'a self,
        key: &'a str,
    ) -> CampaignFuture<'a, Option<CampaignRecord>> {
        let found = self
            .campaigns
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|c| c.idempotency_key.as_deref() == Some(key))
            .cloned();
        Box::pin(async move { Ok(found) })
    }

    fn list_campaigns<'a>(
        &'a self,
        filter: CampaignListFilter,
    ) -> CampaignFuture<'a, (Vec<CampaignRecord>, u64)> {
        let needle = filter.q.as_deref().map(str::to_lowercase);
        let mut rows: Vec<CampaignRecord> = self
            .campaigns
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|c| {
                filter
                    .status
                    .as_deref()
                    .map(|s| c.status == s)
                    .unwrap_or(true)
            })
            .filter(|c| {
                needle.as_deref().is_none_or(|q| {
                    c.title.to_lowercase().contains(q) || c.body.to_lowercase().contains(q)
                })
            })
            .filter(|c| {
                filter.tenant_id.as_deref().is_none_or(|tenant| {
                    c.audience_json.get("_tenant").and_then(Value::as_str) == Some(tenant)
                })
            })
            .cloned()
            .collect();
        rows.sort_by_key(|a| std::cmp::Reverse(a.created_at_unix));
        let total = rows.len() as u64;
        let items = rows
            .into_iter()
            .skip(filter.offset as usize)
            .take(filter.limit as usize)
            .collect();
        Box::pin(async move { Ok((items, total)) })
    }
}
