//! Campaign + delivery persistence (module-owned tables).

use forge_kernel::core::TenantId;
use forge_module_messaging_api::RecipientKind;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use uuid::Uuid;

mod memory_catalog;
mod memory_progress;
mod memory_queue;
mod memory_stats;

#[cfg(feature = "postgres")]
type CampaignDeliveryCountsRow = (String, i64, i64, i64, i64, i64, i64, i64);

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
    /// Owning tenant (ADR-031 §1). Audience JSON no longer carries `_tenant`.
    #[serde(default = "default_tenant")]
    pub tenant_id: String,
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

fn default_tenant() -> String {
    forge_kernel::core::SINGLE_TENANT_ID.to_string()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeliveryRecord {
    pub id: String,
    /// Owning tenant (ADR-031 §1); fan-out inherits the campaign tenant.
    #[serde(default = "default_tenant")]
    pub tenant_id: String,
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
    pub tenant_id: Option<String>,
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
    pub tenant_id: Option<String>,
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

pub trait CampaignCatalogStore: Send + Sync {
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
}

pub trait CampaignDeliveryQueue: Send + Sync {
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

    /// Insert a delivery once. Returns false when the id (or campaign scope
    /// `(campaign_id, user_id, channel)`) already exists.
    fn insert_delivery_if_absent<'a>(&'a self, row: DeliveryRecord) -> CampaignFuture<'a, bool>;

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

    /// Manual retry for `failed` or `uncertain` — resets attempts to 0.
    fn claim_retryable_delivery<'a>(
        &'a self,
        id: &'a str,
        address: &'a str,
        now: u64,
    ) -> CampaignFuture<'a, bool>;
}

pub trait CampaignDeliveryStats: Send + Sync {
    /// Status breakdown for one tenant's campaign scope (`tenant_id = None` is
    /// the explicit platform cross-tenant view).
    fn delivery_stats<'a>(
        &'a self,
        tenant_id: Option<&'a str>,
        campaign_id: Option<&'a str>,
    ) -> CampaignFuture<'a, DeliveryStats>;

    /// Status breakdown per campaign for the given page of ids.
    fn delivery_stats_for<'a>(
        &'a self,
        campaign_ids: &'a [String],
    ) -> CampaignFuture<'a, BTreeMap<String, DeliveryStats>>;
}

pub trait CampaignProgressStore: Send + Sync {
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
}

/// Aggregate campaign store facade over catalog / delivery queue / stats / progress.
pub trait CampaignStore:
    CampaignCatalogStore + CampaignDeliveryQueue + CampaignDeliveryStats + CampaignProgressStore
{
}

/// Frozen recipient snapshot for async campaign fan-out.
///
/// Every method takes the owning tenant explicitly (ADR-031 §1): a campaign
/// snapshot is keyed by `(tenant_id, campaign_id, recipient_kind, user_id)`, so
/// two tenants that reuse one campaign id or one recipient id never share rows.
pub trait RecipientSnapshotStore: Send + Sync {
    fn insert_many<'a>(
        &'a self,
        tenant: &'a TenantId,
        campaign_id: &'a str,
        kind: RecipientKind,
        user_ids: &'a [String],
    ) -> CampaignFuture<'a, u64>;
    fn page_after<'a>(
        &'a self,
        tenant: &'a TenantId,
        campaign_id: &'a str,
        kind: RecipientKind,
        after_user_id: &'a str,
        limit: u64,
    ) -> CampaignFuture<'a, Vec<String>>;
    fn is_empty<'a>(
        &'a self,
        tenant: &'a TenantId,
        campaign_id: &'a str,
        kind: RecipientKind,
    ) -> CampaignFuture<'a, bool>;
}

/// Snapshot key: `(tenant_id, campaign_id, recipient_kind)`.
type SnapshotKey = (String, String, &'static str);

#[derive(Default)]
pub struct MemoryRecipientSnapshotStore {
    /// `(tenant_id, campaign_id, recipient_kind)` → sorted user ids.
    rows: Mutex<BTreeMap<SnapshotKey, Vec<String>>>,
}

impl MemoryRecipientSnapshotStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl RecipientSnapshotStore for MemoryRecipientSnapshotStore {
    fn insert_many<'a>(
        &'a self,
        tenant: &'a TenantId,
        campaign_id: &'a str,
        kind: RecipientKind,
        user_ids: &'a [String],
    ) -> CampaignFuture<'a, u64> {
        let mut guard = self.rows.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard
            .entry(snapshot_key(tenant, campaign_id, kind))
            .or_default();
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
        tenant: &'a TenantId,
        campaign_id: &'a str,
        kind: RecipientKind,
        after_user_id: &'a str,
        limit: u64,
    ) -> CampaignFuture<'a, Vec<String>> {
        let page = self
            .rows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&snapshot_key(tenant, campaign_id, kind))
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

    fn is_empty<'a>(
        &'a self,
        tenant: &'a TenantId,
        campaign_id: &'a str,
        kind: RecipientKind,
    ) -> CampaignFuture<'a, bool> {
        let empty = self
            .rows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&snapshot_key(tenant, campaign_id, kind))
            .map(|rows| rows.is_empty())
            .unwrap_or(true);
        Box::pin(async move { Ok(empty) })
    }
}

fn snapshot_key(tenant: &TenantId, campaign_id: &str, kind: RecipientKind) -> SnapshotKey {
    (
        tenant.as_str().to_string(),
        campaign_id.to_string(),
        kind.as_str(),
    )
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

impl CampaignStore for MemoryCampaignStore {}

pub fn new_campaign_id() -> String {
    Uuid::new_v4().to_string()
}

pub fn new_delivery_id() -> String {
    Uuid::new_v4().to_string()
}

#[cfg(feature = "postgres")]
pub use pg::{PgCampaignStore, PgRecipientSnapshotStore};

#[cfg(feature = "postgres")]
pub mod pg;
