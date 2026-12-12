//! Campaign + delivery persistence (module-owned tables).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use forge_module_messaging_api::RecipientKind;
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use uuid::Uuid;

pub type CampaignFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

fn default_campaign_category() -> String {
    "announce".into()
}

fn default_campaign_locale() -> String {
    "zh".into()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CampaignRecord {
    pub id: String,
    pub title: String,
    pub body: String,
    pub level: String,
    pub link: Option<String>,
    pub audience_kind: String,
    pub audience_json: Value,
    pub channels_json: Value,
    pub status: String,
    pub created_by: Option<String>,
    pub created_at_unix: u64,
    pub sent_at_unix: Option<u64>,
    /// Audience identity namespace for this campaign (operator | member).
    #[serde(default = "default_operator_kind")]
    pub recipient_kind: String,
    /// Inbox category the fan-out lands in (system / security / ops / biz / announce).
    #[serde(default = "default_campaign_category")]
    pub category: String,
    /// Client Idempotency-Key bound to this campaign (send path).
    #[serde(default)]
    pub idempotency_key: Option<String>,
    /// Operator-selected content locale (`zh` | `en`).
    #[serde(default = "default_campaign_locale")]
    pub locale: String,
    /// Keyset cursor for async fan-out (`user_id` of last processed recipient).
    #[serde(default)]
    pub fanout_cursor: Option<String>,
    /// Once true the recipient snapshot is immutable.
    #[serde(default)]
    pub snapshot_frozen: bool,
    #[serde(default)]
    pub fanout_attempts: u32,
    #[serde(default)]
    pub fanout_updated_at: Option<u64>,
    /// Business SMS template key when the campaign includes the SMS channel.
    #[serde(default)]
    pub sms_template_key: Option<String>,
    /// Provider SMS template params (keyed by mapping `param_keys`).
    #[serde(default)]
    pub sms_params_json: Value,
}

fn default_operator_kind() -> String {
    "operator".into()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeliveryRecord {
    pub id: String,
    pub campaign_id: Option<String>,
    pub notification_id: Option<String>,
    pub user_id: String,
    #[serde(default = "default_operator_kind")]
    pub recipient_kind: String,
    pub channel: String,
    pub address: Option<String>,
    pub status: String,
    pub error: Option<String>,
    pub attempts: u32,
    pub updated_at_unix: u64,
    /// Rendered payload snapshot so a failed attempt can be retried in place.
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    /// Internal rendered payload (may hold per-recipient unsubscribe tokens).
    #[serde(default, skip_serializing)]
    pub payload_json: Option<Value>,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub provider_message_id: Option<String>,
    #[serde(default)]
    pub error_class: Option<String>,
    #[serde(default)]
    pub next_attempt_at: Option<u64>,
    #[serde(default)]
    pub lease_until: Option<u64>,
}

/// Delivery counts for a campaign scope (or the whole table).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveryStats {
    pub total: u64,
    pub pending: u64,
    pub sending: u64,
    pub sent: u64,
    pub failed: u64,
    pub skipped: u64,
    pub uncertain: u64,
}

impl DeliveryStats {
    fn record(&mut self, status: &str) {
        self.total += 1;
        match status {
            "pending" | "queued" => self.pending += 1,
            "sending" => self.sending += 1,
            "sent" => self.sent += 1,
            "failed" => self.failed += 1,
            "skipped" => self.skipped += 1,
            "uncertain" => self.uncertain += 1,
            _ => {}
        }
    }

    /// Read-time delivery truth (never persisted).
    pub fn truth(self) -> &'static str {
        if self.pending > 0 || self.sending > 0 {
            "in_flight"
        } else if self.failed > 0 && self.sent > 0 {
            "partial"
        } else if self.failed > 0 {
            "failed"
        } else {
            "accepted"
        }
    }

    /// Progress counters exposed on campaign detail (computed at read time).
    pub fn progress_json(self) -> serde_json::Value {
        serde_json::json!({
            "pending": self.pending,
            "sending": self.sending,
            "sent": self.sent,
            "failed": self.failed,
            "skipped": self.skipped,
            "uncertain": self.uncertain,
        })
    }
}

/// Campaign list query: paging plus status / keyword narrowing.
#[derive(Clone, Debug, Default)]
pub struct CampaignListFilter {
    pub offset: u64,
    pub limit: u64,
    pub status: Option<String>,
    pub q: Option<String>,
}

impl CampaignListFilter {
    pub fn page(offset: u64, limit: u64) -> Self {
        Self {
            offset,
            limit,
            ..Self::default()
        }
    }

    pub fn with_status(mut self, status: impl Into<String>) -> Self {
        let status = status.into();
        let trimmed = status.trim();
        self.status = (!trimmed.is_empty()).then(|| trimmed.to_string());
        self
    }

    pub fn with_search(mut self, q: impl Into<String>) -> Self {
        let q = q.into();
        let trimmed = q.trim();
        self.q = (!trimmed.is_empty()).then(|| trimmed.to_string());
        self
    }
}

/// Delivery list query: paging plus campaign / status narrowing.
#[derive(Clone, Debug, Default)]
pub struct DeliveryListFilter {
    pub offset: u64,
    pub limit: u64,
    pub campaign_id: Option<String>,
    pub status: Option<String>,
}

impl DeliveryListFilter {
    pub fn page(offset: u64, limit: u64) -> Self {
        Self {
            offset,
            limit,
            ..Self::default()
        }
    }

    pub fn with_status(mut self, status: impl Into<String>) -> Self {
        let status = status.into();
        let trimmed = status.trim();
        self.status = (!trimmed.is_empty()).then(|| trimmed.to_string());
        self
    }
}

pub trait CampaignStore: Send + Sync {
    fn save_campaign<'a>(&'a self, row: CampaignRecord) -> CampaignFuture<'a, ()>;
    fn get_campaign<'a>(&'a self, id: &'a str) -> CampaignFuture<'a, Option<CampaignRecord>>;
    fn get_by_idempotency_key<'a>(
        &'a self,
        key: &'a str,
    ) -> CampaignFuture<'a, Option<CampaignRecord>>;
    fn list_campaigns<'a>(
        &'a self,
        filter: CampaignListFilter,
    ) -> CampaignFuture<'a, (Vec<CampaignRecord>, u64)>;
    fn save_delivery<'a>(&'a self, row: DeliveryRecord) -> CampaignFuture<'a, ()>;
    fn get_delivery<'a>(&'a self, id: &'a str) -> CampaignFuture<'a, Option<DeliveryRecord>>;
    fn update_delivery_status<'a>(
        &'a self,
        id: &'a str,
        status: &'a str,
        error: Option<String>,
        attempts: u32,
        now: u64,
    ) -> CampaignFuture<'a, ()>;
    fn list_deliveries<'a>(
        &'a self,
        filter: DeliveryListFilter,
    ) -> CampaignFuture<'a, (Vec<DeliveryRecord>, u64)>;
    /// Atomically move a failed delivery back to `pending` for retry.
    /// Returns false when another retry (or the worker) already moved it on,
    /// so callers never double-send the same attempt.
    fn claim_failed_delivery<'a>(
        &'a self,
        id: &'a str,
        address: &'a str,
        now: u64,
    ) -> CampaignFuture<'a, bool>;
    /// Failed deliveries inside a campaign scope, newest first (retry source).
    fn list_failed_deliveries<'a>(
        &'a self,
        campaign_id: Option<&'a str>,
        limit: u64,
    ) -> CampaignFuture<'a, Vec<DeliveryRecord>>;
    /// Status breakdown for one campaign scope (or the whole table).
    fn delivery_stats<'a>(
        &'a self,
        campaign_id: Option<&'a str>,
    ) -> CampaignFuture<'a, DeliveryStats>;
    /// Status breakdown per campaign for the given page of ids.
    fn delivery_stats_for<'a>(
        &'a self,
        campaign_ids: &'a [String],
    ) -> CampaignFuture<'a, BTreeMap<String, DeliveryStats>>;

    /// Insert a delivery once. Returns false when the id (or campaign scope
    /// `(campaign_id, user_id, channel)`) already exists.
    fn insert_delivery_if_absent<'a>(
        &'a self,
        row: DeliveryRecord,
    ) -> CampaignFuture<'a, bool>;

    /// Claim a `pending` row (or an expired `sending` lease) for work.
    fn claim_delivery<'a>(
        &'a self,
        id: &'a str,
        now: u64,
        lease_secs: u64,
    ) -> CampaignFuture<'a, bool>;

    /// Terminal finish (`sent` / `failed` / `skipped` / `uncertain` / `disabled`).
    fn finish_delivery<'a>(
        &'a self,
        id: &'a str,
        status: &'a str,
        error_class: Option<String>,
        provider: Option<String>,
        provider_message_id: Option<String>,
        attempts: u32,
        now: u64,
    ) -> CampaignFuture<'a, ()>;

    /// Park a transient/rate-limited attempt until `next_attempt_at`.
    fn defer_delivery<'a>(
        &'a self,
        id: &'a str,
        next_attempt_at: u64,
        error_class: Option<String>,
        attempts: u32,
        now: u64,
    ) -> CampaignFuture<'a, ()>;

    /// Expired `sending` leases become `uncertain` (never auto-retried).
    fn reset_expired_leases<'a>(&'a self, now: u64) -> CampaignFuture<'a, u64>;

    /// Due pending rows ready for the redispatch sweeper.
    fn list_due_pending<'a>(
        &'a self,
        now: u64,
        limit: u64,
    ) -> CampaignFuture<'a, Vec<DeliveryRecord>>;

    /// Campaigns whose fan-out heartbeat is stale.
    fn list_stalled_campaigns<'a>(
        &'a self,
        now: u64,
        stall_secs: u64,
    ) -> CampaignFuture<'a, Vec<CampaignRecord>>;

    /// Persist fan-out cursor / heartbeat.
    fn save_fanout_progress<'a>(
        &'a self,
        campaign_id: &'a str,
        cursor: Option<String>,
        fanout_updated_at: u64,
        fanout_attempts: u32,
    ) -> CampaignFuture<'a, ()>;

    /// Manual retry for `failed` or `uncertain` — resets attempts to 0.
    fn claim_retryable_delivery<'a>(
        &'a self,
        id: &'a str,
        address: &'a str,
        now: u64,
    ) -> CampaignFuture<'a, bool>;
}

/// Frozen recipient snapshot for async campaign fan-out.
pub trait RecipientSnapshotStore: Send + Sync {
    fn insert_many<'a>(
        &'a self,
        campaign_id: &'a str,
        kind: RecipientKind,
        user_ids: &'a [String],
    ) -> CampaignFuture<'a, u64>;
    fn page_after<'a>(
        &'a self,
        campaign_id: &'a str,
        kind: RecipientKind,
        after_user_id: &'a str,
        limit: u64,
    ) -> CampaignFuture<'a, Vec<String>>;
    fn is_empty<'a>(&'a self, campaign_id: &'a str, kind: RecipientKind) -> CampaignFuture<'a, bool>;
}

#[derive(Default)]
pub struct MemoryRecipientSnapshotStore {
    rows: Mutex<BTreeMap<(String, &'static str), Vec<String>>>,
}

impl MemoryRecipientSnapshotStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl RecipientSnapshotStore for MemoryRecipientSnapshotStore {
    fn insert_many<'a>(
        &'a self,
        campaign_id: &'a str,
        kind: RecipientKind,
        user_ids: &'a [String],
    ) -> CampaignFuture<'a, u64> {
        let mut guard = self.rows.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard.entry((campaign_id.to_string(), kind.as_str())).or_default();
        let mut inserted = 0u64;
        for user_id in user_ids {
            if !entry.iter().any(|existing| existing == user_id) {
                entry.push(user_id.clone());
                inserted += 1;
            }
        }
        entry.sort();
        Box::pin(async move { Ok(inserted) })
    }

    fn page_after<'a>(
        &'a self,
        campaign_id: &'a str,
        kind: RecipientKind,
        after_user_id: &'a str,
        limit: u64,
    ) -> CampaignFuture<'a, Vec<String>> {
        let page = self
            .rows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&(campaign_id.to_string(), kind.as_str()))
            .map(|rows| {
                rows.iter()
                    .filter(|user_id| user_id.as_str() > after_user_id)
                    .take(limit as usize)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        Box::pin(async move { Ok(page) })
    }

    fn is_empty<'a>(&'a self, campaign_id: &'a str, kind: RecipientKind) -> CampaignFuture<'a, bool> {
        let empty = self
            .rows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&(campaign_id.to_string(), kind.as_str()))
            .map(|rows| rows.is_empty())
            .unwrap_or(true);
        Box::pin(async move { Ok(empty) })
    }
}

#[derive(Default)]
pub struct MemoryCampaignStore {
    campaigns: Mutex<Vec<CampaignRecord>>,
    deliveries: Mutex<Vec<DeliveryRecord>>,
}

impl MemoryCampaignStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl CampaignStore for MemoryCampaignStore {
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
        let mut rows: Vec<_> = self
            .deliveries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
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

    fn delivery_stats<'a>(
        &'a self,
        campaign_id: Option<&'a str>,
    ) -> CampaignFuture<'a, DeliveryStats> {
        let mut stats = DeliveryStats::default();
        for d in self
            .deliveries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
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

    fn insert_delivery_if_absent<'a>(
        &'a self,
        row: DeliveryRecord,
    ) -> CampaignFuture<'a, bool> {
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
                && row
                    .lease_until
                    .map(|lease| lease < now)
                    .unwrap_or(true));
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
            if row.status == "sending"
                && row
                    .lease_until
                    .map(|lease| lease < now)
                    .unwrap_or(false)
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
                    && row
                        .next_attempt_at
                        .map(|at| at <= now)
                        .unwrap_or(true)
            })
            .cloned()
            .collect();
        rows.sort_by_key(|row| row.updated_at_unix);
        rows.truncate(limit as usize);
        Box::pin(async move { Ok(rows) })
    }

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
                    && row
                        .fanout_updated_at
                        .map(|at| at < cutoff)
                        .unwrap_or(true)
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

    fn claim_retryable_delivery<'a>(
        &'a self,
        id: &'a str,
        address: &'a str,
        now: u64,
    ) -> CampaignFuture<'a, bool> {
        let mut guard = self.deliveries.lock().unwrap_or_else(|e| e.into_inner());
        let Some(row) = guard.iter_mut().find(|row| {
            row.id == id && matches!(row.status.as_str(), "failed" | "uncertain")
        }) else {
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

pub fn new_campaign_id() -> String {
    Uuid::new_v4().to_string()
}

pub fn new_delivery_id() -> String {
    Uuid::new_v4().to_string()
}

/// Module-owned DDL (campaigns + deliveries). Inbox columns are host N+1.
pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS messaging_campaigns (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    level TEXT NOT NULL DEFAULT 'info',
    link TEXT,
    audience_kind TEXT NOT NULL,
    audience_json JSONB NOT NULL DEFAULT '{}'::jsonb,
    channels_json JSONB NOT NULL DEFAULT '[]'::jsonb,
    status TEXT NOT NULL DEFAULT 'draft',
    created_by TEXT,
    created_at BIGINT NOT NULL,
    sent_at BIGINT,
    idempotency_key TEXT
);
CREATE INDEX IF NOT EXISTS messaging_campaigns_created_idx
    ON messaging_campaigns(created_at DESC);
CREATE UNIQUE INDEX IF NOT EXISTS messaging_campaigns_idem_idx
    ON messaging_campaigns(idempotency_key)
    WHERE idempotency_key IS NOT NULL;

CREATE TABLE IF NOT EXISTS messaging_deliveries (
    id TEXT PRIMARY KEY,
    campaign_id TEXT,
    notification_id TEXT,
    user_id TEXT NOT NULL,
    channel TEXT NOT NULL,
    address TEXT,
    status TEXT NOT NULL DEFAULT 'pending',
    error TEXT,
    attempts INT NOT NULL DEFAULT 0,
    updated_at BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS messaging_deliveries_campaign_idx
    ON messaging_deliveries(campaign_id);
CREATE INDEX IF NOT EXISTS messaging_deliveries_status_idx
    ON messaging_deliveries(status, updated_at);
"#;

/// Ledger fragment v2 — durable client idempotency keys on campaigns.
pub const SCHEMA_SQL_V2: &str = r#"
ALTER TABLE messaging_campaigns
    ADD COLUMN IF NOT EXISTS idempotency_key TEXT;
CREATE UNIQUE INDEX IF NOT EXISTS messaging_campaigns_idem_idx
    ON messaging_campaigns(idempotency_key)
    WHERE idempotency_key IS NOT NULL;
"#;

/// Ledger fragment v4 — campaign category, retry payload snapshot, list index.
pub const SCHEMA_SQL_V4: &str = r#"
ALTER TABLE messaging_campaigns
    ADD COLUMN IF NOT EXISTS category TEXT NOT NULL DEFAULT 'announce';
CREATE INDEX IF NOT EXISTS messaging_campaigns_status_idx
    ON messaging_campaigns(status, created_at DESC);
ALTER TABLE messaging_deliveries ADD COLUMN IF NOT EXISTS title TEXT;
ALTER TABLE messaging_deliveries ADD COLUMN IF NOT EXISTS body TEXT;
"#;

/// Ledger fragment v5 — delivery state machine, fan-out snapshot, stats columns.
pub const SCHEMA_SQL_V5: &str = r#"
DELETE FROM messaging_deliveries a USING messaging_deliveries b
WHERE a.campaign_id IS NOT NULL AND a.campaign_id = b.campaign_id
  AND a.user_id = b.user_id AND a.channel = b.channel
  AND (a.updated_at < b.updated_at OR (a.updated_at = b.updated_at AND a.id < b.id));
CREATE UNIQUE INDEX IF NOT EXISTS messaging_deliveries_scope_idx
    ON messaging_deliveries (campaign_id, user_id, channel)
    WHERE campaign_id IS NOT NULL;
ALTER TABLE messaging_deliveries
    ADD COLUMN IF NOT EXISTS payload_json JSONB,
    ADD COLUMN IF NOT EXISTS provider TEXT,
    ADD COLUMN IF NOT EXISTS provider_message_id TEXT,
    ADD COLUMN IF NOT EXISTS error_class TEXT,
    ADD COLUMN IF NOT EXISTS next_attempt_at BIGINT,
    ADD COLUMN IF NOT EXISTS lease_until BIGINT;
ALTER TABLE messaging_campaigns
    ADD COLUMN IF NOT EXISTS locale TEXT NOT NULL DEFAULT 'zh',
    ADD COLUMN IF NOT EXISTS fanout_cursor TEXT,
    ADD COLUMN IF NOT EXISTS snapshot_frozen BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN IF NOT EXISTS fanout_attempts INT NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS fanout_updated_at BIGINT;
CREATE TABLE IF NOT EXISTS messaging_campaign_recipients (
    campaign_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    PRIMARY KEY (campaign_id, user_id)
);
CREATE INDEX IF NOT EXISTS messaging_deliveries_due_idx
    ON messaging_deliveries (status, next_attempt_at, attempts)
    WHERE status = 'pending';
CREATE INDEX IF NOT EXISTS messaging_deliveries_lease_idx
    ON messaging_deliveries (status, lease_until)
    WHERE status = 'sending';
"#;

/// Ledger fragment v9 — campaign SMS template mapping fields.
pub const SCHEMA_SQL_V9: &str = r#"
ALTER TABLE messaging_campaigns
    ADD COLUMN IF NOT EXISTS sms_template_key TEXT,
    ADD COLUMN IF NOT EXISTS sms_params_json JSONB NOT NULL DEFAULT '{}'::jsonb;
"#;

/// Ledger fragment v11 — recipient_kind on campaigns / recipients / deliveries.
pub const SCHEMA_SQL_V11: &str = r#"
ALTER TABLE messaging_campaigns
    ADD COLUMN IF NOT EXISTS recipient_kind TEXT NOT NULL DEFAULT 'operator';
ALTER TABLE messaging_campaign_recipients
    ADD COLUMN IF NOT EXISTS recipient_kind TEXT NOT NULL DEFAULT 'operator';
ALTER TABLE messaging_campaign_recipients
    DROP CONSTRAINT IF EXISTS messaging_campaign_recipients_pkey;
ALTER TABLE messaging_campaign_recipients
    ADD PRIMARY KEY (campaign_id, recipient_kind, user_id);

ALTER TABLE messaging_deliveries
    ADD COLUMN IF NOT EXISTS recipient_kind TEXT NOT NULL DEFAULT 'operator';
DROP INDEX IF EXISTS messaging_deliveries_scope_idx;
CREATE UNIQUE INDEX messaging_deliveries_scope_idx
    ON messaging_deliveries (campaign_id, recipient_kind, user_id, channel)
    WHERE campaign_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS messaging_deliveries_kind_status_idx
    ON messaging_deliveries (recipient_kind, campaign_id, status);
"#;

#[cfg(feature = "postgres")]
pub use pg::{PgCampaignStore, PgRecipientSnapshotStore};

#[cfg(feature = "postgres")]
mod pg {
    use super::{
        CampaignFuture, CampaignListFilter, CampaignRecord, CampaignStore, DeliveryListFilter,
        DeliveryRecord, DeliveryStats, RecipientSnapshotStore,
    };
    use crate::escape_like_pattern;
    use forge_data_postgres::PgDatabase;
    use forge_module_messaging_api::RecipientKind;
    use serde_json::Value;
    use std::collections::BTreeMap;

    pub struct PgCampaignStore {
        db: PgDatabase,
    }

    impl PgCampaignStore {
        pub fn new(db: PgDatabase) -> Self {
            Self { db }
        }
    }

    pub struct PgRecipientSnapshotStore {
        db: PgDatabase,
    }

    impl PgRecipientSnapshotStore {
        pub fn new(db: PgDatabase) -> Self {
            Self { db }
        }
    }

    fn map_sqlx(e: sqlx::Error) -> String {
        format!("db: {e}")
    }

    const CAMP_SELECT: &str = "SELECT id, title, body, level, link, audience_kind, audience_json,
                            channels_json, status, created_by, created_at, sent_at,
                            recipient_kind, idempotency_key, category, locale, fanout_cursor,
                            snapshot_frozen, fanout_attempts, fanout_updated_at,
                            sms_template_key, sms_params_json
                     FROM messaging_campaigns";

    #[derive(sqlx::FromRow)]
    struct CampRow {
        id: String,
        title: String,
        body: String,
        level: String,
        link: Option<String>,
        audience_kind: String,
        audience_json: Value,
        channels_json: Value,
        status: String,
        created_by: Option<String>,
        created_at: i64,
        sent_at: Option<i64>,
        recipient_kind: String,
        idempotency_key: Option<String>,
        category: String,
        locale: String,
        fanout_cursor: Option<String>,
        snapshot_frozen: bool,
        fanout_attempts: i32,
        fanout_updated_at: Option<i64>,
        sms_template_key: Option<String>,
        sms_params_json: Value,
    }

    fn map_camp_row(r: CampRow) -> CampaignRecord {
        CampaignRecord {
            id: r.id,
            title: r.title,
            body: r.body,
            level: r.level,
            link: r.link,
            audience_kind: r.audience_kind,
            audience_json: r.audience_json,
            channels_json: r.channels_json,
            status: r.status,
            created_by: r.created_by,
            created_at_unix: r.created_at.max(0) as u64,
            sent_at_unix: r.sent_at.map(|v| v.max(0) as u64),
            recipient_kind: r.recipient_kind,
            idempotency_key: r.idempotency_key,
            category: r.category,
            locale: r.locale,
            fanout_cursor: r.fanout_cursor,
            snapshot_frozen: r.snapshot_frozen,
            fanout_attempts: r.fanout_attempts.max(0) as u32,
            fanout_updated_at: r.fanout_updated_at.map(|v| v.max(0) as u64),
            sms_template_key: r.sms_template_key,
            sms_params_json: r.sms_params_json,
        }
    }

    const DEL_SELECT: &str = "SELECT id, campaign_id, notification_id, user_id, recipient_kind,
                            channel, address, status, error, attempts, updated_at, title, body,
                            payload_json, provider, provider_message_id, error_class,
                            next_attempt_at, lease_until
                     FROM messaging_deliveries";

    #[derive(sqlx::FromRow)]
    struct DelRow {
        id: String,
        campaign_id: Option<String>,
        notification_id: Option<String>,
        user_id: String,
        recipient_kind: String,
        channel: String,
        address: Option<String>,
        status: String,
        error: Option<String>,
        attempts: i32,
        updated_at: i64,
        title: Option<String>,
        body: Option<String>,
        payload_json: Option<Value>,
        provider: Option<String>,
        provider_message_id: Option<String>,
        error_class: Option<String>,
        next_attempt_at: Option<i64>,
        lease_until: Option<i64>,
    }

    fn map_del_row(r: DelRow) -> DeliveryRecord {
        DeliveryRecord {
            id: r.id,
            campaign_id: r.campaign_id,
            notification_id: r.notification_id,
            user_id: r.user_id,
            recipient_kind: r.recipient_kind,
            channel: r.channel,
            address: r.address,
            status: r.status,
            error: r.error,
            attempts: r.attempts.max(0) as u32,
            updated_at_unix: r.updated_at.max(0) as u64,
            title: r.title,
            body: r.body,
            payload_json: r.payload_json,
            provider: r.provider,
            provider_message_id: r.provider_message_id,
            error_class: r.error_class,
            next_attempt_at: r.next_attempt_at.map(|v| v.max(0) as u64),
            lease_until: r.lease_until.map(|v| v.max(0) as u64),
        }
    }

    impl RecipientSnapshotStore for PgRecipientSnapshotStore {
        fn insert_many<'a>(
            &'a self,
            campaign_id: &'a str,
            kind: RecipientKind,
            user_ids: &'a [String],
        ) -> CampaignFuture<'a, u64> {
            Box::pin(async move {
                let mut inserted = 0u64;
                for user_id in user_ids {
                    let result = sqlx::query(
                        "INSERT INTO messaging_campaign_recipients
                           (campaign_id, recipient_kind, user_id)
                         VALUES ($1, $2, $3)
                         ON CONFLICT DO NOTHING",
                    )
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
            campaign_id: &'a str,
            kind: RecipientKind,
            after_user_id: &'a str,
            limit: u64,
        ) -> CampaignFuture<'a, Vec<String>> {
            Box::pin(async move {
                let rows: Vec<(String,)> = sqlx::query_as(
                    "SELECT user_id FROM messaging_campaign_recipients
                     WHERE campaign_id = $1 AND recipient_kind = $2 AND user_id > $3
                     ORDER BY user_id
                     LIMIT $4",
                )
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

        fn is_empty<'a>(&'a self, campaign_id: &'a str, kind: RecipientKind) -> CampaignFuture<'a, bool> {
            Box::pin(async move {
                let (count,): (i64,) = sqlx::query_as(
                    "SELECT COUNT(*) FROM messaging_campaign_recipients
                     WHERE campaign_id = $1 AND recipient_kind = $2",
                )
                .bind(campaign_id)
                .bind(kind.as_str())
                .fetch_one(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(count == 0)
            })
        }
    }

    impl CampaignStore for PgCampaignStore {
        fn save_campaign<'a>(&'a self, row: CampaignRecord) -> CampaignFuture<'a, ()> {
            Box::pin(async move {
                sqlx::query(
                    "INSERT INTO messaging_campaigns
                       (id, title, body, level, link, audience_kind, audience_json,
                        channels_json, status, created_by, created_at, sent_at, recipient_kind,
                        idempotency_key, category, locale, fanout_cursor, snapshot_frozen,
                        fanout_attempts, fanout_updated_at, sms_template_key, sms_params_json)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22)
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
                let row = sqlx::query_as::<_, CampRow>(&sql)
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
                let row = sqlx::query_as::<_, CampRow>(&sql)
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
                            OR body ILIKE $2 ESCAPE '\\')",
                )
                .bind(&filter.status)
                .bind(&pattern)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                let sql = format!(
                    "{CAMP_SELECT}
                     WHERE ($1::text IS NULL OR status = $1)
                       AND ($2::text IS NULL
                            OR title ILIKE $2 ESCAPE '\\'
                            OR body ILIKE $2 ESCAPE '\\')
                     ORDER BY created_at DESC
                     LIMIT $3 OFFSET $4"
                );
                let rows = sqlx::query_as::<_, CampRow>(&sql)
                    .bind(&filter.status)
                    .bind(&pattern)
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
                let row = sqlx::query_as::<_, DelRow>(&sql)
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
                       AND ($2::text IS NULL OR status = $2)",
                )
                .bind(&filter.campaign_id)
                .bind(&filter.status)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                let sql = format!(
                    "{DEL_SELECT}
                     WHERE ($1::text IS NULL OR campaign_id = $1)
                       AND ($2::text IS NULL OR status = $2)
                     ORDER BY updated_at DESC
                     LIMIT $3 OFFSET $4"
                );
                let rows = sqlx::query_as::<_, DelRow>(&sql)
                    .bind(&filter.campaign_id)
                    .bind(&filter.status)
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
                let rows = sqlx::query_as::<_, DelRow>(&sql)
                    .bind(campaign_id)
                    .bind(limit as i64)
                    .fetch_all(self.db.pool())
                    .await
                    .map_err(map_sqlx)?;
                Ok(rows.into_iter().map(map_del_row).collect())
            })
        }

        fn delivery_stats<'a>(
            &'a self,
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
                         WHERE ($1::text IS NULL OR campaign_id = $1)",
                )
                .bind(campaign_id)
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
                let rows: Vec<(String, i64, i64, i64, i64, i64, i64, i64)> = sqlx::query_as(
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
                let rows = sqlx::query_as::<_, DelRow>(&sql)
                    .bind(now as i64)
                    .bind(limit as i64)
                    .fetch_all(self.db.pool())
                    .await
                    .map_err(map_sqlx)?;
                Ok(rows.into_iter().map(map_del_row).collect())
            })
        }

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
                let rows = sqlx::query_as::<_, CampRow>(&sql)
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
}
