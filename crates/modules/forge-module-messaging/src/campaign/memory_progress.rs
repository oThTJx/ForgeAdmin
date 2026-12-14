use super::*;

impl CampaignProgressStore for MemoryCampaignStore {
    fn list_stalled_campaigns<'a>(
        &'a self,
        now: u64,
        stall_secs: u64,
    ) -> CampaignFuture<'a, Vec<CampaignRecord>> {
        let cutoff = now.saturating_sub(stall_secs);
        let rows: Vec<_> = self
            .campaigns
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|row| {
                matches!(row.status.as_str(), "queued" | "sending")
                    && row.fanout_updated_at.map(|at| at < cutoff).unwrap_or(true)
            })
            .cloned()
            .collect();
        Box::pin(async move { Ok(rows) })
    }

    fn save_fanout_progress<'a>(
        &'a self,
        campaign_id: &'a str,
        cursor: Option<String>,
        fanout_updated_at: u64,
        fanout_attempts: u32,
    ) -> CampaignFuture<'a, ()> {
        let mut guard = self.campaigns.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(row) = guard.iter_mut().find(|row| row.id == campaign_id) {
            row.fanout_cursor = cursor;
            row.fanout_updated_at = Some(fanout_updated_at);
            row.fanout_attempts = fanout_attempts;
        }
        Box::pin(async { Ok(()) })
    }
}
