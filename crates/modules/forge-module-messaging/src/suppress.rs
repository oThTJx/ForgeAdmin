//! Per-channel / address opt-out (suppression) list.

use serde::{Deserialize, Serialize};
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use uuid::Uuid;

pub type SuppressFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SuppressionRecord {
    pub id: String,
    pub channel: String,
    pub address: String,
    pub reason: Option<String>,
    pub created_by: Option<String>,
    pub created_at_unix: u64,
    /// How the address entered the list (`admin` | `unsubscribe` | …).
    #[serde(default = "default_suppression_source")]
    pub source: String,
}

fn default_suppression_source() -> String {
    "admin".into()
}

pub trait SuppressionStore: Send + Sync {
    fn list<'a>(
        &'a self,
        offset: u64,
        limit: u64,
    ) -> SuppressFuture<'a, (Vec<SuppressionRecord>, u64)>;
    fn add<'a>(&'a self, row: SuppressionRecord) -> SuppressFuture<'a, ()>;
    fn remove<'a>(&'a self, id: &'a str) -> SuppressFuture<'a, bool>;
    fn is_suppressed<'a>(&'a self, channel: &'a str, address: &'a str) -> SuppressFuture<'a, bool>;
}

#[derive(Default)]
pub struct MemorySuppressionStore {
    inner: Mutex<Vec<SuppressionRecord>>,
}

impl MemorySuppressionStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl SuppressionStore for MemorySuppressionStore {
    fn list<'a>(
        &'a self,
        offset: u64,
        limit: u64,
    ) -> SuppressFuture<'a, (Vec<SuppressionRecord>, u64)> {
        let mut rows = self.inner.lock().unwrap_or_else(|e| e.into_inner()).clone();
        rows.sort_by_key(|a| std::cmp::Reverse(a.created_at_unix));
        let total = rows.len() as u64;
        let items = rows
            .into_iter()
            .skip(offset as usize)
            .take(limit as usize)
            .collect();
        Box::pin(async move { Ok((items, total)) })
    }

    fn add<'a>(&'a self, row: SuppressionRecord) -> SuppressFuture<'a, ()> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let address = normalize_suppression_address(&row.channel, &row.address);
        if let Some(existing) = g
            .iter_mut()
            .find(|r| {
                r.channel == row.channel
                    && normalize_suppression_address(&r.channel, &r.address)
                        .eq_ignore_ascii_case(&address)
            })
        {
            *existing = SuppressionRecord { address, ..row };
        } else {
            g.push(SuppressionRecord { address, ..row });
        }
        Box::pin(async { Ok(()) })
    }

    fn remove<'a>(&'a self, id: &'a str) -> SuppressFuture<'a, bool> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let before = g.len();
        g.retain(|r| r.id != id);
        let removed = g.len() != before;
        Box::pin(async move { Ok(removed) })
    }

    fn is_suppressed<'a>(&'a self, channel: &'a str, address: &'a str) -> SuppressFuture<'a, bool> {
        let address = normalize_suppression_address(channel, address);
        let found = self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|r| {
                r.channel == channel
                    && normalize_suppression_address(&r.channel, &r.address)
                        .eq_ignore_ascii_case(&address)
            });
        Box::pin(async move { Ok(found) })
    }
}

/// One normalization for suppression writes and lookups; otherwise an operator
/// can suppress `+86 139-0000-1111` and still send to `+861390001111`.
pub fn normalize_suppression_address(channel: &str, address: &str) -> String {
    let parsed = match channel {
        "email" => Some(forge_module_messaging_api::Channel::Email),
        "sms" => Some(forge_module_messaging_api::Channel::Sms),
        _ => None,
    };
    match parsed {
        Some(channel) => forge_module_messaging_api::normalize_address(channel, address)
            .unwrap_or_else(|_| address.trim().to_string()),
        None => address.trim().to_string(),
    }
}

pub fn new_suppression_id() -> String {
    Uuid::new_v4().to_string()
}

pub const SCHEMA_SQL_V3: &str = r#"
CREATE TABLE IF NOT EXISTS messaging_suppressions (
    id TEXT PRIMARY KEY,
    channel TEXT NOT NULL,
    address TEXT NOT NULL,
    reason TEXT,
    created_by TEXT,
    created_at BIGINT NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS messaging_suppressions_addr_idx
    ON messaging_suppressions(channel, lower(address));
"#;

#[cfg(feature = "postgres")]
pub use pg::PgSuppressionStore;

#[cfg(feature = "postgres")]
mod pg {
    use super::{SuppressFuture, SuppressionRecord, SuppressionStore};
    use forge_data_postgres::PgDatabase;

    pub struct PgSuppressionStore {
        db: PgDatabase,
    }

    impl PgSuppressionStore {
        pub fn new(db: PgDatabase) -> Self {
            Self { db }
        }
    }

    fn map_sqlx(e: sqlx::Error) -> String {
        format!("db: {e}")
    }

    impl SuppressionStore for PgSuppressionStore {
        fn list<'a>(
            &'a self,
            offset: u64,
            limit: u64,
        ) -> SuppressFuture<'a, (Vec<SuppressionRecord>, u64)> {
            Box::pin(async move {
                let (total,): (i64,) =
                    sqlx::query_as("SELECT COUNT(*) FROM messaging_suppressions")
                        .fetch_one(self.db.pool())
                        .await
                        .map_err(map_sqlx)?;
                let rows = sqlx::query_as::<
                    _,
                    (
                        String,
                        String,
                        String,
                        Option<String>,
                        Option<String>,
                        i64,
                        String,
                    ),
                >(
                    "SELECT id, channel, address, reason, created_by, created_at, source
                     FROM messaging_suppressions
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
                        .map(|r| SuppressionRecord {
                            id: r.0,
                            channel: r.1,
                            address: r.2,
                            reason: r.3,
                            created_by: r.4,
                            created_at_unix: r.5.max(0) as u64,
                            source: r.6,
                        })
                        .collect(),
                    total.max(0) as u64,
                ))
            })
        }

        fn add<'a>(&'a self, row: SuppressionRecord) -> SuppressFuture<'a, ()> {
            Box::pin(async move {
                let address = super::normalize_suppression_address(&row.channel, &row.address);
                sqlx::query(
                    "DELETE FROM messaging_suppressions
                     WHERE channel = $1 AND lower(address) = lower($2)",
                )
                .bind(&row.channel)
                .bind(&address)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                sqlx::query(
                    "INSERT INTO messaging_suppressions
                       (id, channel, address, reason, created_by, created_at, source)
                     VALUES ($1,$2,$3,$4,$5,$6,$7)",
                )
                .bind(&row.id)
                .bind(&row.channel)
                .bind(&address)
                .bind(&row.reason)
                .bind(&row.created_by)
                .bind(row.created_at_unix as i64)
                .bind(&row.source)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(())
            })
        }

        fn remove<'a>(&'a self, id: &'a str) -> SuppressFuture<'a, bool> {
            Box::pin(async move {
                let result = sqlx::query("DELETE FROM messaging_suppressions WHERE id = $1")
                    .bind(id)
                    .execute(self.db.pool())
                    .await
                    .map_err(map_sqlx)?;
                Ok(result.rows_affected() > 0)
            })
        }

        fn is_suppressed<'a>(
            &'a self,
            channel: &'a str,
            address: &'a str,
        ) -> SuppressFuture<'a, bool> {
            Box::pin(async move {
                let address = super::normalize_suppression_address(channel, address);
                let (n,): (i64,) = sqlx::query_as(
                    "SELECT COUNT(*) FROM messaging_suppressions
                     WHERE channel = $1 AND lower(address) = lower($2)",
                )
                .bind(channel)
                .bind(address)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(n > 0)
            })
        }
    }
}
