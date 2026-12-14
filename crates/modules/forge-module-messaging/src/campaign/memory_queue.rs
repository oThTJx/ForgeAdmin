use super::*;

impl CampaignDeliveryQueue for MemoryCampaignStore {
    fn save_delivery<'a>(&'a self, row: DeliveryRecord) -> CampaignFuture<'a, ()> {
        let mut g = self.deliveries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = g.iter_mut().find(|d| d.id == row.id) {
            *existing = row;
        } else {
            g.push(row);
        }
        Box::pin(async { Ok(()) })
    }

    fn get_delivery<'a>(&'a self, id: &'a str) -> CampaignFuture<'a, Option<DeliveryRecord>> {
        let found = self
            .deliveries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|d| d.id == id)
            .cloned();
        Box::pin(async move { Ok(found) })
    }

    fn update_delivery_status<'a>(
        &'a self,
        id: &'a str,
        status: &'a str,
        error: Option<String>,
        attempts: u32,
        now: u64,
    ) -> CampaignFuture<'a, ()> {
        let mut g = self.deliveries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(row) = g.iter_mut().find(|d| d.id == id) {
            row.status = status.into();
            row.error = error;
            row.attempts = attempts;
            row.updated_at_unix = now;
        }
        Box::pin(async { Ok(()) })
    }

    fn list_deliveries<'a>(
        &'a self,
        filter: DeliveryListFilter,
    ) -> CampaignFuture<'a, (Vec<DeliveryRecord>, u64)> {
        let allowed_campaigns: Option<std::collections::BTreeSet<String>> =
            filter.tenant_id.as_deref().map(|tenant| {
                self.campaigns
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .iter()
                    .filter(|c| {
                        c.audience_json.get("_tenant").and_then(Value::as_str) == Some(tenant)
                    })
                    .map(|c| c.id.clone())
                    .collect()
            });
        let mut rows: Vec<_> = self
            .deliveries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|d| {
                allowed_campaigns
                    .as_ref()
                    .is_none_or(|set| d.campaign_id.as_deref().is_some_and(|id| set.contains(id)))
            })
            .filter(|d| {
                filter
                    .campaign_id
                    .as_deref()
                    .map(|cid| d.campaign_id.as_deref() == Some(cid))
                    .unwrap_or(true)
            })
            .filter(|d| {
                filter
                    .status
                    .as_deref()
                    .map(|s| d.status == s)
                    .unwrap_or(true)
            })
            .cloned()
            .collect();
        rows.sort_by_key(|a| std::cmp::Reverse(a.updated_at_unix));
        let total = rows.len() as u64;
        let items = rows
            .into_iter()
            .skip(filter.offset as usize)
            .take(filter.limit as usize)
            .collect();
        Box::pin(async move { Ok((items, total)) })
    }

    fn claim_failed_delivery<'a>(
        &'a self,
        id: &'a str,
        address: &'a str,
        now: u64,
    ) -> CampaignFuture<'a, bool> {
        let mut guard = self.deliveries.lock().unwrap_or_else(|e| e.into_inner());
        let Some(row) = guard
            .iter_mut()
            .find(|row| row.id == id && row.status == "failed")
        else {
            return Box::pin(async { Ok(false) });
        };
        row.status = "pending".into();
        row.error = None;
        row.address = Some(address.to_string());
        row.updated_at_unix = now;
        Box::pin(async { Ok(true) })
    }

    fn list_failed_deliveries<'a>(
        &'a self,
        campaign_id: Option<&'a str>,
        limit: u64,
    ) -> CampaignFuture<'a, Vec<DeliveryRecord>> {
        let mut rows: Vec<_> = self
            .deliveries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|d| {
                campaign_id
                    .map(|cid| d.campaign_id.as_deref() == Some(cid))
                    .unwrap_or(true)
                    && d.status == "failed"
            })
            .cloned()
            .collect();
        rows.sort_by_key(|a| std::cmp::Reverse(a.updated_at_unix));
        rows.truncate(limit as usize);
        Box::pin(async move { Ok(rows) })
    }

    fn insert_delivery_if_absent<'a>(&'a self, row: DeliveryRecord) -> CampaignFuture<'a, bool> {
        let mut guard = self.deliveries.lock().unwrap_or_else(|e| e.into_inner());
        if guard.iter().any(|existing| existing.id == row.id) {
            return Box::pin(async { Ok(false) });
        }
        if let Some(campaign_id) = row.campaign_id.as_deref() {
            if guard.iter().any(|existing| {
                existing.campaign_id.as_deref() == Some(campaign_id)
                    && existing.user_id == row.user_id
                    && existing.channel == row.channel
            }) {
                return Box::pin(async { Ok(false) });
            }
        }
        guard.push(row);
        Box::pin(async { Ok(true) })
    }

    fn claim_delivery<'a>(
        &'a self,
        id: &'a str,
        now: u64,
        lease_secs: u64,
    ) -> CampaignFuture<'a, bool> {
        let mut guard = self.deliveries.lock().unwrap_or_else(|e| e.into_inner());
        let Some(row) = guard.iter_mut().find(|row| row.id == id) else {
            return Box::pin(async { Ok(false) });
        };
        let claimable = row.status == "pending"
            || (row.status == "sending"
                && row.lease_until.map(|lease| lease < now).unwrap_or(true));
        if !claimable {
            return Box::pin(async { Ok(false) });
        }
        row.status = "sending".into();
        row.lease_until = Some(now.saturating_add(lease_secs));
        row.updated_at_unix = now;
        Box::pin(async { Ok(true) })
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
        let mut guard = self.deliveries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(row) = guard.iter_mut().find(|row| row.id == id) {
            row.status = status.into();
            row.error_class = error_class;
            row.provider = provider;
            row.provider_message_id = provider_message_id;
            row.attempts = attempts;
            row.updated_at_unix = now;
            row.lease_until = None;
            row.next_attempt_at = None;
        }
        Box::pin(async { Ok(()) })
    }

    fn defer_delivery<'a>(
        &'a self,
        id: &'a str,
        next_attempt_at: u64,
        error_class: Option<String>,
        attempts: u32,
        now: u64,
    ) -> CampaignFuture<'a, ()> {
        let mut guard = self.deliveries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(row) = guard.iter_mut().find(|row| row.id == id) {
            row.status = "pending".into();
            row.next_attempt_at = Some(next_attempt_at);
            row.error_class = error_class;
            row.attempts = attempts;
            row.updated_at_unix = now;
            row.lease_until = None;
        }
        Box::pin(async { Ok(()) })
    }

    fn reset_expired_leases<'a>(&'a self, now: u64) -> CampaignFuture<'a, u64> {
        let mut guard = self.deliveries.lock().unwrap_or_else(|e| e.into_inner());
        let mut count = 0u64;
        for row in guard.iter_mut() {
            if row.status == "sending" && row.lease_until.map(|lease| lease < now).unwrap_or(false)
            {
                row.status = "uncertain".into();
                row.error_class = Some("unknown".into());
                row.lease_until = None;
                row.updated_at_unix = now;
                count += 1;
            }
        }
        Box::pin(async move { Ok(count) })
    }

    fn list_due_pending<'a>(
        &'a self,
        now: u64,
        limit: u64,
    ) -> CampaignFuture<'a, Vec<DeliveryRecord>> {
        let mut rows: Vec<_> = self
            .deliveries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|row| {
                row.status == "pending"
                    && row.attempts < 5
                    && row.next_attempt_at.map(|at| at <= now).unwrap_or(true)
            })
            .cloned()
            .collect();
        rows.sort_by_key(|row| row.updated_at_unix);
        rows.truncate(limit as usize);
        Box::pin(async move { Ok(rows) })
    }

    fn claim_retryable_delivery<'a>(
        &'a self,
        id: &'a str,
        address: &'a str,
        now: u64,
    ) -> CampaignFuture<'a, bool> {
        let mut guard = self.deliveries.lock().unwrap_or_else(|e| e.into_inner());
        let Some(row) = guard
            .iter_mut()
            .find(|row| row.id == id && matches!(row.status.as_str(), "failed" | "uncertain"))
        else {
            return Box::pin(async { Ok(false) });
        };
        row.status = "pending".into();
        row.attempts = 0;
        row.error = None;
        row.error_class = None;
        row.next_attempt_at = None;
        row.lease_until = None;
        row.address = Some(address.to_string());
        row.updated_at_unix = now;
        Box::pin(async { Ok(true) })
    }
}
