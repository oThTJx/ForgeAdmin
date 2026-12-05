//! Campaign + delivery persistence (module-owned tables).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use uuid::Uuid;

pub type CampaignFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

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
}

pub trait CampaignStore: Send + Sync {
    fn save_campaign<'a>(&'a self, row: CampaignRecord) -> CampaignFuture<'a, ()>;
    fn get_campaign<'a>(&'a self, id: &'a str) -> CampaignFuture<'a, Option<CampaignRecord>>;
    fn list_campaigns<'a>(
        &'a self,
        offset: u64,
        limit: u64,
    ) -> CampaignFuture<'a, (Vec<CampaignRecord>, u64)>;
    fn save_delivery<'a>(&'a self, row: DeliveryRecord) -> CampaignFuture<'a, ()>;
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
        campaign_id: Option<&'a str>,
        offset: u64,
        limit: u64,
    ) -> CampaignFuture<'a, (Vec<DeliveryRecord>, u64)>;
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

    fn list_campaigns<'a>(
        &'a self,
        offset: u64,
        limit: u64,
    ) -> CampaignFuture<'a, (Vec<CampaignRecord>, u64)> {
        let mut rows = self
            .campaigns
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        rows.sort_by(|a, b| b.created_at_unix.cmp(&a.created_at_unix));
        let total = rows.len() as u64;
        let items = rows
            .into_iter()
            .skip(offset as usize)
            .take(limit as usize)
            .collect();
        Box::pin(async move { Ok((items, total)) })
    }

    fn save_delivery<'a>(&'a self, row: DeliveryRecord) -> CampaignFuture<'a, ()> {
        self.deliveries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(row);
        Box::pin(async { Ok(()) })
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
        campaign_id: Option<&'a str>,
        offset: u64,
        limit: u64,
    ) -> CampaignFuture<'a, (Vec<DeliveryRecord>, u64)> {
        let mut rows: Vec<_> = self
            .deliveries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|d| campaign_id.map(|cid| d.campaign_id.as_deref() == Some(cid)).unwrap_or(true))
            .cloned()
            .collect();
        rows.sort_by(|a, b| b.updated_at_unix.cmp(&a.updated_at_unix));
        let total = rows.len() as u64;
        let items = rows
            .into_iter()
            .skip(offset as usize)
            .take(limit as usize)
            .collect();
        Box::pin(async move { Ok((items, total)) })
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
    sent_at BIGINT
);
CREATE INDEX IF NOT EXISTS messaging_campaigns_created_idx
    ON messaging_campaigns(created_at DESC);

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

#[cfg(feature = "postgres")]
pub use pg::PgCampaignStore;

#[cfg(feature = "postgres")]
mod pg {
    use super::{CampaignFuture, CampaignRecord, CampaignStore, DeliveryRecord};
    use forge_data_postgres::PgDatabase;
    use serde_json::Value;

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

    impl CampaignStore for PgCampaignStore {
        fn save_campaign<'a>(&'a self, row: CampaignRecord) -> CampaignFuture<'a, ()> {
            Box::pin(async move {
                sqlx::query(
                    "INSERT INTO messaging_campaigns
                       (id, title, body, level, link, audience_kind, audience_json,
                        channels_json, status, created_by, created_at, sent_at)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)
                     ON CONFLICT (id) DO UPDATE SET
                       title = EXCLUDED.title,
                       body = EXCLUDED.body,
                       level = EXCLUDED.level,
                       link = EXCLUDED.link,
                       audience_kind = EXCLUDED.audience_kind,
                       audience_json = EXCLUDED.audience_json,
                       channels_json = EXCLUDED.channels_json,
                       status = EXCLUDED.status,
                       sent_at = EXCLUDED.sent_at",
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
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(())
            })
        }

        fn get_campaign<'a>(&'a self, id: &'a str) -> CampaignFuture<'a, Option<CampaignRecord>> {
            Box::pin(async move {
                let row = sqlx::query_as::<_, (
                    String, String, String, String, Option<String>, String, Value, Value, String,
                    Option<String>, i64, Option<i64>,
                )>(
                    "SELECT id, title, body, level, link, audience_kind, audience_json,
                            channels_json, status, created_by, created_at, sent_at
                     FROM messaging_campaigns WHERE id = $1",
                )
                .bind(id)
                .fetch_optional(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(row.map(|r| CampaignRecord {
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
                }))
            })
        }

        fn list_campaigns<'a>(
            &'a self,
            offset: u64,
            limit: u64,
        ) -> CampaignFuture<'a, (Vec<CampaignRecord>, u64)> {
            Box::pin(async move {
                let (total,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM messaging_campaigns")
                    .fetch_one(self.db.pool())
                    .await
                    .map_err(map_sqlx)?;
                let rows = sqlx::query_as::<_, (
                    String, String, String, String, Option<String>, String, Value, Value, String,
                    Option<String>, i64, Option<i64>,
                )>(
                    "SELECT id, title, body, level, link, audience_kind, audience_json,
                            channels_json, status, created_by, created_at, sent_at
                     FROM messaging_campaigns
                     ORDER BY created_at DESC
                     LIMIT $1 OFFSET $2",
                )
                .bind(limit as i64)
                .bind(offset as i64)
                .fetch_all(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok((
                    rows.into_iter()
                        .map(|r| CampaignRecord {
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
                        })
                        .collect(),
                    total.max(0) as u64,
                ))
            })
        }

        fn save_delivery<'a>(&'a self, row: DeliveryRecord) -> CampaignFuture<'a, ()> {
            Box::pin(async move {
                sqlx::query(
                    "INSERT INTO messaging_deliveries
                       (id, campaign_id, notification_id, user_id, channel, address,
                        status, error, attempts, updated_at)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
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
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(())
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
            campaign_id: Option<&'a str>,
            offset: u64,
            limit: u64,
        ) -> CampaignFuture<'a, (Vec<DeliveryRecord>, u64)> {
            Box::pin(async move {
                let (total,): (i64,) = if let Some(cid) = campaign_id {
                    sqlx::query_as(
                        "SELECT COUNT(*) FROM messaging_deliveries WHERE campaign_id = $1",
                    )
                    .bind(cid)
                    .fetch_one(self.db.pool())
                    .await
                    .map_err(map_sqlx)?
                } else {
                    sqlx::query_as("SELECT COUNT(*) FROM messaging_deliveries")
                        .fetch_one(self.db.pool())
                        .await
                        .map_err(map_sqlx)?
                };
                let rows = sqlx::query_as::<_, (
                    String, Option<String>, Option<String>, String, String, Option<String>, String,
                    Option<String>, i32, i64,
                )>(
                    "SELECT id, campaign_id, notification_id, user_id, channel, address,
                            status, error, attempts, updated_at
                     FROM messaging_deliveries
                     WHERE ($1::text IS NULL OR campaign_id = $1)
                     ORDER BY updated_at DESC
                     LIMIT $2 OFFSET $3",
                )
                .bind(campaign_id)
                .bind(limit as i64)
                .bind(offset as i64)
                .fetch_all(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok((
                    rows.into_iter()
                        .map(|r| DeliveryRecord {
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
                        })
                        .collect(),
                    total.max(0) as u64,
                ))
            })
        }
    }
}
