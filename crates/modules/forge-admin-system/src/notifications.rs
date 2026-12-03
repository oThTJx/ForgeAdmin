//! In-app notification center: per-user persistent messages (bell + inbox).
//!
//! Producers (e.g. user created / password reset) write through the store; the
//! HTTP layer only ever exposes the caller's own rows.

use serde::{Deserialize, Serialize};
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NotificationRecord {
    pub id: String,
    pub user_id: String,
    pub title: String,
    pub body: String,
    /// `info` | `warning` | `success` (client hint only).
    pub level: String,
    /// Optional in-app path to open from the bell.
    pub link: Option<String>,
    pub read_at_unix: Option<u64>,
    pub created_at_unix: u64,
}

impl NotificationRecord {
    pub fn new(
        user_id: impl Into<String>,
        title: impl Into<String>,
        body: impl Into<String>,
        now: u64,
    ) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            user_id: user_id.into(),
            title: title.into(),
            body: body.into(),
            level: "info".into(),
            link: None,
            read_at_unix: None,
            created_at_unix: now,
        }
    }

    pub fn with_link(mut self, link: impl Into<String>) -> Self {
        self.link = Some(link.into());
        self
    }

    pub fn with_level(mut self, level: impl Into<String>) -> Self {
        self.level = level.into();
        self
    }
}

pub type NotificationFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

pub trait NotificationStore: Send + Sync {
    fn create<'a>(&'a self, record: NotificationRecord) -> NotificationFuture<'a, ()>;
    /// `(rows, total, unread)` newest first.
    fn page<'a>(
        &'a self,
        user_id: &'a str,
        offset: u64,
        limit: u64,
        unread_only: bool,
    ) -> NotificationFuture<'a, (Vec<NotificationRecord>, u64, u64)>;
    fn mark_read<'a>(
        &'a self,
        user_id: &'a str,
        ids: &'a [String],
        now: u64,
    ) -> NotificationFuture<'a, u64>;
    fn mark_all_read<'a>(&'a self, user_id: &'a str, now: u64) -> NotificationFuture<'a, u64>;
}

#[derive(Default)]
pub struct MemoryNotificationStore {
    inner: Mutex<Vec<NotificationRecord>>,
}

impl MemoryNotificationStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl NotificationStore for MemoryNotificationStore {
    fn create<'a>(&'a self, record: NotificationRecord) -> NotificationFuture<'a, ()> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(record);
        Box::pin(async { Ok(()) })
    }

    fn page<'a>(
        &'a self,
        user_id: &'a str,
        offset: u64,
        limit: u64,
        unread_only: bool,
    ) -> NotificationFuture<'a, (Vec<NotificationRecord>, u64, u64)> {
        let mut rows: Vec<NotificationRecord> = self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|n| n.user_id == user_id)
            .cloned()
            .collect();
        let unread = rows.iter().filter(|n| n.read_at_unix.is_none()).count() as u64;
        if unread_only {
            rows.retain(|n| n.read_at_unix.is_none());
        }
        rows.sort_by(|a, b| {
            b.created_at_unix
                .cmp(&a.created_at_unix)
                .then_with(|| b.id.cmp(&a.id))
        });
        let total = rows.len() as u64;
        let items = rows
            .into_iter()
            .skip(offset as usize)
            .take(limit as usize)
            .collect();
        Box::pin(async move { Ok((items, total, unread)) })
    }

    fn mark_read<'a>(
        &'a self,
        user_id: &'a str,
        ids: &'a [String],
        now: u64,
    ) -> NotificationFuture<'a, u64> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut updated = 0;
        for n in guard.iter_mut() {
            if n.user_id == user_id && n.read_at_unix.is_none() && ids.contains(&n.id) {
                n.read_at_unix = Some(now);
                updated += 1;
            }
        }
        Box::pin(async move { Ok(updated) })
    }

    fn mark_all_read<'a>(&'a self, user_id: &'a str, now: u64) -> NotificationFuture<'a, u64> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut updated = 0;
        for n in guard.iter_mut() {
            if n.user_id == user_id && n.read_at_unix.is_none() {
                n.read_at_unix = Some(now);
                updated += 1;
            }
        }
        Box::pin(async move { Ok(updated) })
    }
}

#[cfg(feature = "postgres")]
pub use pg::PgNotificationStore;
#[cfg(feature = "postgres")]
pub use pg::SCHEMA_SQL as PG_NOTIFICATIONS_SCHEMA_SQL;

#[cfg(feature = "postgres")]
mod pg {
    use super::{NotificationFuture, NotificationRecord, NotificationStore};
    use forge_data_postgres::PgDatabase;

    pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_notifications (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    level TEXT NOT NULL DEFAULT 'info',
    link TEXT,
    read_at BIGINT,
    created_at BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS forge_notifications_user_idx
    ON forge_notifications(user_id, created_at DESC);
"#;

    type Row = (
        String,
        String,
        String,
        String,
        String,
        Option<String>,
        Option<i64>,
        i64,
    );

    fn row_to_record(r: Row) -> NotificationRecord {
        let (id, user_id, title, body, level, link, read_at, created_at) = r;
        NotificationRecord {
            id,
            user_id,
            title,
            body,
            level,
            link,
            read_at_unix: read_at.map(|v| v.max(0) as u64),
            created_at_unix: created_at.max(0) as u64,
        }
    }

    pub struct PgNotificationStore {
        db: PgDatabase,
    }

    impl PgNotificationStore {
        pub fn new(db: PgDatabase) -> Self {
            Self { db }
        }
    }

    fn map_sqlx(e: sqlx::Error) -> String {
        format!("db: {e}")
    }

    impl NotificationStore for PgNotificationStore {
        fn create<'a>(&'a self, record: NotificationRecord) -> NotificationFuture<'a, ()> {
            Box::pin(async move {
                sqlx::query(
                    "INSERT INTO forge_notifications
                       (id, user_id, title, body, level, link, read_at, created_at)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
                )
                .bind(&record.id)
                .bind(&record.user_id)
                .bind(&record.title)
                .bind(&record.body)
                .bind(&record.level)
                .bind(&record.link)
                .bind(record.read_at_unix.map(|v| v as i64))
                .bind(record.created_at_unix as i64)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(())
            })
        }

        fn page<'a>(
            &'a self,
            user_id: &'a str,
            offset: u64,
            limit: u64,
            unread_only: bool,
        ) -> NotificationFuture<'a, (Vec<NotificationRecord>, u64, u64)> {
            Box::pin(async move {
                let (total, unread): (i64, i64) = sqlx::query_as(
                    "SELECT COUNT(*),
                            COUNT(*) FILTER (WHERE read_at IS NULL)
                     FROM forge_notifications WHERE user_id = $1",
                )
                .bind(user_id)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                let rows = sqlx::query_as::<_, Row>(
                    "SELECT id, user_id, title, body, level, link, read_at, created_at
                     FROM forge_notifications
                     WHERE user_id = $1 AND ($4 = FALSE OR read_at IS NULL)
                     ORDER BY created_at DESC, id DESC
                     LIMIT $2 OFFSET $3",
                )
                .bind(user_id)
                .bind(limit as i64)
                .bind(offset as i64)
                .bind(unread_only)
                .fetch_all(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok((
                    rows.into_iter().map(row_to_record).collect(),
                    total.max(0) as u64,
                    unread.max(0) as u64,
                ))
            })
        }

        fn mark_read<'a>(
            &'a self,
            user_id: &'a str,
            ids: &'a [String],
            now: u64,
        ) -> NotificationFuture<'a, u64> {
            Box::pin(async move {
                if ids.is_empty() {
                    return Ok(0);
                }
                let result = sqlx::query(
                    "UPDATE forge_notifications SET read_at = $2
                     WHERE user_id = $1 AND read_at IS NULL AND id = ANY($3)",
                )
                .bind(user_id)
                .bind(now as i64)
                .bind(ids)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(result.rows_affected())
            })
        }

        fn mark_all_read<'a>(&'a self, user_id: &'a str, now: u64) -> NotificationFuture<'a, u64> {
            Box::pin(async move {
                let result = sqlx::query(
                    "UPDATE forge_notifications SET read_at = $2
                     WHERE user_id = $1 AND read_at IS NULL",
                )
                .bind(user_id)
                .bind(now as i64)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(result.rows_affected())
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(user: &str, title: &str, now: u64) -> NotificationRecord {
        NotificationRecord::new(user, title, "body", now)
    }

    #[tokio::test]
    async fn page_is_scoped_and_orders_newest_first() {
        let store = MemoryNotificationStore::new();
        store.create(record("alice", "old", 10)).await.unwrap();
        store.create(record("alice", "new", 20)).await.unwrap();
        store.create(record("bob", "other", 30)).await.unwrap();

        let (rows, total, unread) = store.page("alice", 0, 10, false).await.unwrap();
        assert_eq!(total, 2);
        assert_eq!(unread, 2);
        assert_eq!(rows[0].title, "new");
        assert_eq!(rows[1].title, "old");
    }

    #[tokio::test]
    async fn mark_read_and_unread_filter() {
        let store = MemoryNotificationStore::new();
        store.create(record("alice", "a", 10)).await.unwrap();
        store.create(record("alice", "b", 20)).await.unwrap();
        let (rows, _, _) = store.page("alice", 0, 10, false).await.unwrap();
        let updated = store
            .mark_read("alice", &[rows[0].id.clone()], 99)
            .await
            .unwrap();
        assert_eq!(updated, 1);

        let (unread_rows, _, unread) = store.page("alice", 0, 10, true).await.unwrap();
        assert_eq!(unread, 1);
        assert_eq!(unread_rows.len(), 1);

        assert_eq!(store.mark_all_read("alice", 100).await.unwrap(), 1);
        assert_eq!(store.page("alice", 0, 10, true).await.unwrap().2, 0);
    }

    #[tokio::test]
    async fn users_cannot_touch_other_rows() {
        let store = MemoryNotificationStore::new();
        store.create(record("bob", "b", 10)).await.unwrap();
        let (rows, _, _) = store.page("bob", 0, 10, false).await.unwrap();
        let updated = store
            .mark_read("alice", &[rows[0].id.clone()], 99)
            .await
            .unwrap();
        assert_eq!(updated, 0);
        assert_eq!(store.page("bob", 0, 10, true).await.unwrap().2, 1);
    }
}
