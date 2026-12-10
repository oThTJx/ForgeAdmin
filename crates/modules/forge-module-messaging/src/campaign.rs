//! Campaign + delivery persistence (module-owned tables).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use uuid::Uuid;

pub type CampaignFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

fn default_campaign_category() -> String {
    "announce".into()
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
    /// Inbox category the fan-out lands in (system / security / ops / biz / announce).
    #[serde(default = "default_campaign_category")]
    pub category: String,
    /// Client Idempotency-Key bound to this campaign (send path).
    #[serde(default)]
    pub idempotency_key: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeliveryRecord {
    pub id: String,
    pub campaign_id: Option<String>,
    pub notification_id: Option<String>,
    pub user_id: String,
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
}

/// Delivery counts for a campaign scope (or the whole table).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveryStats {
    pub total: u64,
    pub pending: u64,
    pub sent: u64,
    pub failed: u64,
    pub skipped: u64,
}

impl DeliveryStats {
    fn record(&mut self, status: &str) {
        self.total += 1;
        match status {
            "pending" => self.pending += 1,
            "sent" => self.sent += 1,
            "failed" => self.failed += 1,
            "skipped" => self.skipped += 1,
            _ => {}
        }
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

#[cfg(feature = "postgres")]
pub use pg::PgCampaignStore;

#[cfg(feature = "postgres")]
mod pg {
    use super::{
        CampaignFuture, CampaignListFilter, CampaignRecord, CampaignStore, DeliveryListFilter,
        DeliveryRecord, DeliveryStats,
    };
    use crate::escape_like_pattern;
    use forge_data_postgres::PgDatabase;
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

    fn map_sqlx(e: sqlx::Error) -> String {
        format!("db: {e}")
    }

    const CAMP_SELECT: &str = "SELECT id, title, body, level, link, audience_kind, audience_json,
                            channels_json, status, created_by, created_at, sent_at,
                            idempotency_key, category
                     FROM messaging_campaigns";

    type CampRow = (
        String,
        String,
        String,
        String,
        Option<String>,
        String,
        Value,
        Value,
        String,
        Option<String>,
        i64,
        Option<i64>,
        Option<String>,
        String,
    );

    fn map_camp_row(r: CampRow) -> CampaignRecord {
        CampaignRecord {
            id: r.0,
            title: r.1,
            body: r.2,
            level: r.3,
            link: r.4,
            audience_kind: r.5,
            audience_json: r.6,
            channels_json: r.7,
            status: r.8,
            created_by: r.9,
            created_at_unix: r.10.max(0) as u64,
            sent_at_unix: r.11.map(|v| v.max(0) as u64),
            idempotency_key: r.12,
            category: r.13,
        }
    }

    const DEL_SELECT: &str = "SELECT id, campaign_id, notification_id, user_id, channel, address,
                            status, error, attempts, updated_at, title, body
                     FROM messaging_deliveries";

    type DelRow = (
        String,
        Option<String>,
        Option<String>,
        String,
        String,
        Option<String>,
        String,
        Option<String>,
        i32,
        i64,
        Option<String>,
        Option<String>,
    );

    fn map_del_row(r: DelRow) -> DeliveryRecord {
        DeliveryRecord {
            id: r.0,
            campaign_id: r.1,
            notification_id: r.2,
            user_id: r.3,
            channel: r.4,
            address: r.5,
            status: r.6,
            error: r.7,
            attempts: r.8.max(0) as u32,
            updated_at_unix: r.9.max(0) as u64,
            title: r.10,
            body: r.11,
        }
    }

    impl CampaignStore for PgCampaignStore {
        fn save_campaign<'a>(&'a self, row: CampaignRecord) -> CampaignFuture<'a, ()> {
            Box::pin(async move {
                sqlx::query(
                    "INSERT INTO messaging_campaigns
                       (id, title, body, level, link, audience_kind, audience_json,
                        channels_json, status, created_by, created_at, sent_at,
                        idempotency_key, category)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)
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
                       category = EXCLUDED.category,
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
                .bind(&row.idempotency_key)
                .bind(&row.category)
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
                       (id, campaign_id, notification_id, user_id, channel, address,
                        status, error, attempts, updated_at, title, body)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)
                     ON CONFLICT (id) DO UPDATE SET
                       campaign_id = EXCLUDED.campaign_id,
                       notification_id = EXCLUDED.notification_id,
                       user_id = EXCLUDED.user_id,
                       channel = EXCLUDED.channel,
                       address = EXCLUDED.address,
                       status = EXCLUDED.status,
                       error = EXCLUDED.error,
                       attempts = EXCLUDED.attempts,
                       updated_at = EXCLUDED.updated_at,
                       title = EXCLUDED.title,
                       body = EXCLUDED.body",
                )
                .bind(&row.id)
                .bind(&row.campaign_id)
                .bind(&row.notification_id)
                .bind(&row.user_id)
                .bind(&row.channel)
                .bind(&row.address)
                .bind(&row.status)
                .bind(&row.error)
                .bind(row.attempts as i32)
                .bind(row.updated_at_unix as i64)
                .bind(&row.title)
                .bind(&row.body)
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
                let (total, pending, sent, failed, skipped): (i64, i64, i64, i64, i64) =
                    sqlx::query_as(
                        "SELECT COUNT(*),
                                COUNT(*) FILTER (WHERE status = 'pending'),
                                COUNT(*) FILTER (WHERE status = 'sent'),
                                COUNT(*) FILTER (WHERE status = 'failed'),
                                COUNT(*) FILTER (WHERE status = 'skipped')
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
                    sent: sent.max(0) as u64,
                    failed: failed.max(0) as u64,
                    skipped: skipped.max(0) as u64,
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
                let rows: Vec<(String, i64, i64, i64, i64, i64)> = sqlx::query_as(
                    "SELECT campaign_id,
                            COUNT(*),
                            COUNT(*) FILTER (WHERE status = 'pending'),
                            COUNT(*) FILTER (WHERE status = 'sent'),
                            COUNT(*) FILTER (WHERE status = 'failed'),
                            COUNT(*) FILTER (WHERE status = 'skipped')
                     FROM messaging_deliveries
                     WHERE campaign_id = ANY($1)
                     GROUP BY campaign_id",
                )
                .bind(campaign_ids)
                .fetch_all(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                for (id, total, pending, sent, failed, skipped) in rows {
                    out.insert(
                        id,
                        DeliveryStats {
                            total: total.max(0) as u64,
                            pending: pending.max(0) as u64,
                            sent: sent.max(0) as u64,
                            failed: failed.max(0) as u64,
                            skipped: skipped.max(0) as u64,
                        },
                    );
                }
                Ok(out)
            })
        }
    }
}
