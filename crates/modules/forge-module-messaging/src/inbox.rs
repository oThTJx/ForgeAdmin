//! Per-user inbox backed by `forge_notifications` (host-owned table + additive columns).

use forge_module_messaging_api::InboxMessage;
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use uuid::Uuid;

pub type InboxFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InboxRecord {
    pub id: String,
    pub user_id: String,
    pub title: String,
    pub body: String,
    pub level: String,
    pub link: Option<String>,
    pub category: String,
    pub campaign_id: Option<String>,
    pub source_module: Option<String>,
    pub read_at_unix: Option<u64>,
    pub created_at_unix: u64,
}

impl InboxRecord {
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
            category: "system".into(),
            campaign_id: None,
            source_module: None,
            read_at_unix: None,
            created_at_unix: now,
        }
    }

    pub fn with_level(mut self, level: impl Into<String>) -> Self {
        self.level = level.into();
        self
    }

    pub fn with_link(mut self, link: impl Into<String>) -> Self {
        self.link = Some(link.into());
        self
    }

    pub fn into_message(self) -> InboxMessage {
        InboxMessage {
            id: self.id,
            user_id: self.user_id,
            title: self.title,
            body: self.body,
            level: self.level,
            link: self.link,
            category: self.category,
            campaign_id: self.campaign_id,
            source_module: self.source_module,
            read_at_unix: self.read_at_unix,
            created_at_unix: self.created_at_unix,
        }
    }
}

pub trait InboxStore: Send + Sync {
    fn create<'a>(&'a self, record: InboxRecord) -> InboxFuture<'a, ()>;
    fn page<'a>(
        &'a self,
        user_id: &'a str,
        offset: u64,
        limit: u64,
        unread_only: bool,
    ) -> InboxFuture<'a, (Vec<InboxRecord>, u64, u64)>;
    fn mark_read<'a>(
        &'a self,
        user_id: &'a str,
        ids: &'a [String],
        now: u64,
    ) -> InboxFuture<'a, u64>;
    fn mark_unread<'a>(
        &'a self,
        user_id: &'a str,
        ids: &'a [String],
    ) -> InboxFuture<'a, u64>;
    fn mark_all_read<'a>(&'a self, user_id: &'a str, now: u64) -> InboxFuture<'a, u64>;
    /// Transfer selected inbox rows to another user (ops assign).
    fn assign<'a>(
        &'a self,
        from_user_id: &'a str,
        ids: &'a [String],
        to_user_id: &'a str,
    ) -> InboxFuture<'a, u64>;
}

#[derive(Default)]
pub struct MemoryInboxStore {
    inner: Mutex<Vec<InboxRecord>>,
}

impl MemoryInboxStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl InboxStore for MemoryInboxStore {
    fn create<'a>(&'a self, record: InboxRecord) -> InboxFuture<'a, ()> {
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
    ) -> InboxFuture<'a, (Vec<InboxRecord>, u64, u64)> {
        let mut rows: Vec<InboxRecord> = self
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
    ) -> InboxFuture<'a, u64> {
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

    fn mark_unread<'a>(
        &'a self,
        user_id: &'a str,
        ids: &'a [String],
    ) -> InboxFuture<'a, u64> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut updated = 0;
        for n in guard.iter_mut() {
            if n.user_id == user_id && n.read_at_unix.is_some() && ids.contains(&n.id) {
                n.read_at_unix = None;
                updated += 1;
            }
        }
        Box::pin(async move { Ok(updated) })
    }

    fn mark_all_read<'a>(&'a self, user_id: &'a str, now: u64) -> InboxFuture<'a, u64> {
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

    fn assign<'a>(
        &'a self,
        from_user_id: &'a str,
        ids: &'a [String],
        to_user_id: &'a str,
    ) -> InboxFuture<'a, u64> {
        if from_user_id == to_user_id || to_user_id.is_empty() || ids.is_empty() {
            return Box::pin(async { Ok(0) });
        }
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut updated = 0;
        for n in guard.iter_mut() {
            if n.user_id == from_user_id && ids.contains(&n.id) {
                n.user_id = to_user_id.to_string();
                updated += 1;
            }
        }
        Box::pin(async move { Ok(updated) })
    }
}

#[cfg(feature = "postgres")]
pub use pg::PgInboxStore;

#[cfg(feature = "postgres")]
mod pg {
    use super::{InboxFuture, InboxRecord, InboxStore};
    use forge_data_postgres::PgDatabase;

    type Row = (
        String,
        String,
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<i64>,
        i64,
    );

    fn row_to_record(r: Row) -> InboxRecord {
        let (
            id,
            user_id,
            title,
            body,
            level,
            link,
            category,
            campaign_id,
            source_module,
            read_at,
            created_at,
        ) = r;
        InboxRecord {
            id,
            user_id,
            title,
            body,
            level,
            link,
            category: category.unwrap_or_else(|| "system".into()),
            campaign_id,
            source_module,
            read_at_unix: read_at.map(|v| v.max(0) as u64),
            created_at_unix: created_at.max(0) as u64,
        }
    }

    pub struct PgInboxStore {
        db: PgDatabase,
    }

    impl PgInboxStore {
        pub fn new(db: PgDatabase) -> Self {
            Self { db }
        }
    }

    fn map_sqlx(e: sqlx::Error) -> String {
        format!("db: {e}")
    }

    impl InboxStore for PgInboxStore {
        fn create<'a>(&'a self, record: InboxRecord) -> InboxFuture<'a, ()> {
            Box::pin(async move {
                sqlx::query(
                    "INSERT INTO forge_notifications
                       (id, user_id, title, body, level, link, category, campaign_id,
                        source_module, read_at, created_at)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)",
                )
                .bind(&record.id)
                .bind(&record.user_id)
                .bind(&record.title)
                .bind(&record.body)
                .bind(&record.level)
                .bind(&record.link)
                .bind(&record.category)
                .bind(&record.campaign_id)
                .bind(&record.source_module)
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
        ) -> InboxFuture<'a, (Vec<InboxRecord>, u64, u64)> {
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
                    "SELECT id, user_id, title, body, level, link,
                            category, campaign_id, source_module, read_at, created_at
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
        ) -> InboxFuture<'a, u64> {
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

        fn mark_unread<'a>(
            &'a self,
            user_id: &'a str,
            ids: &'a [String],
        ) -> InboxFuture<'a, u64> {
            Box::pin(async move {
                if ids.is_empty() {
                    return Ok(0);
                }
                let result = sqlx::query(
                    "UPDATE forge_notifications SET read_at = NULL
                     WHERE user_id = $1 AND read_at IS NOT NULL AND id = ANY($2)",
                )
                .bind(user_id)
                .bind(ids)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(result.rows_affected())
            })
        }

        fn mark_all_read<'a>(&'a self, user_id: &'a str, now: u64) -> InboxFuture<'a, u64> {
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

        fn assign<'a>(
            &'a self,
            from_user_id: &'a str,
            ids: &'a [String],
            to_user_id: &'a str,
        ) -> InboxFuture<'a, u64> {
            Box::pin(async move {
                if from_user_id == to_user_id || to_user_id.is_empty() || ids.is_empty() {
                    return Ok(0);
                }
                let result = sqlx::query(
                    "UPDATE forge_notifications SET user_id = $2
                     WHERE user_id = $1 AND id = ANY($3)",
                )
                .bind(from_user_id)
                .bind(to_user_id)
                .bind(ids)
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

    #[tokio::test]
    async fn page_is_scoped_and_orders_newest_first() {
        let store = MemoryInboxStore::new();
        store
            .create(InboxRecord::new("alice", "old", "body", 10))
            .await
            .unwrap();
        store
            .create(InboxRecord::new("alice", "new", "body", 20))
            .await
            .unwrap();
        store
            .create(InboxRecord::new("bob", "other", "body", 30))
            .await
            .unwrap();
        let (rows, total, unread) = store.page("alice", 0, 10, false).await.unwrap();
        assert_eq!(total, 2);
        assert_eq!(unread, 2);
        assert_eq!(rows[0].title, "new");
    }
}
