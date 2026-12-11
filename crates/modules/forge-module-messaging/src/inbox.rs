//! Per-user inbox backed by `forge_notifications` (host-owned table + additive columns).

use forge_module_messaging_api::InboxMessage;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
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

/// Inbox page query: paging plus category / keyword narrowing.
#[derive(Clone, Debug, Default)]
pub struct InboxFilter {
    pub offset: u64,
    pub limit: u64,
    pub unread_only: bool,
    pub category: Option<String>,
    pub q: Option<String>,
}

impl InboxFilter {
    pub fn page(offset: u64, limit: u64) -> Self {
        Self {
            offset,
            limit,
            ..Self::default()
        }
    }

    pub fn with_category(mut self, category: impl Into<String>) -> Self {
        let category = category.into();
        let trimmed = category.trim();
        self.category = (!trimmed.is_empty()).then(|| trimmed.to_string());
        self
    }

    pub fn with_search(mut self, q: impl Into<String>) -> Self {
        let q = q.into();
        let trimmed = q.trim();
        self.q = (!trimmed.is_empty()).then(|| trimmed.to_string());
        self
    }
}

/// Legacy rows may carry an empty category; treat them as `system` everywhere.
pub(crate) fn effective_category(raw: &str) -> &str {
    if raw.trim().is_empty() {
        "system"
    } else {
        raw
    }
}

/// Per-category inbox counters for message-center tabs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxCategoryCount {
    pub category: String,
    pub total: u64,
    pub unread: u64,
}

pub trait InboxStore: Send + Sync {
    fn create<'a>(&'a self, record: InboxRecord) -> InboxFuture<'a, ()>;
    /// Insert once by id. Returns false when the id already exists.
    fn create_if_absent<'a>(&'a self, record: InboxRecord) -> InboxFuture<'a, bool>;
    /// Filtered page. Returns `(rows, filtered_total, unread_total)` where
    /// `unread_total` spans all of the user's messages (badge / clear-read state).
    fn page<'a>(
        &'a self,
        user_id: &'a str,
        filter: InboxFilter,
    ) -> InboxFuture<'a, (Vec<InboxRecord>, u64, u64)>;
    fn category_counts<'a>(&'a self, user_id: &'a str) -> InboxFuture<'a, Vec<InboxCategoryCount>>;
    fn mark_read<'a>(
        &'a self,
        user_id: &'a str,
        ids: &'a [String],
        now: u64,
    ) -> InboxFuture<'a, u64>;
    fn mark_unread<'a>(&'a self, user_id: &'a str, ids: &'a [String]) -> InboxFuture<'a, u64>;
    fn mark_all_read<'a>(&'a self, user_id: &'a str, now: u64) -> InboxFuture<'a, u64>;
    /// Permanently remove selected rows owned by the user.
    fn delete<'a>(&'a self, user_id: &'a str, ids: &'a [String]) -> InboxFuture<'a, u64>;
    /// Permanently remove every read row owned by the user.
    fn clear_read<'a>(&'a self, user_id: &'a str) -> InboxFuture<'a, u64>;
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

    fn create_if_absent<'a>(&'a self, record: InboxRecord) -> InboxFuture<'a, bool> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if guard.iter().any(|existing| existing.id == record.id) {
            return Box::pin(async { Ok(false) });
        }
        guard.push(record);
        Box::pin(async { Ok(true) })
    }

    fn page<'a>(
        &'a self,
        user_id: &'a str,
        filter: InboxFilter,
    ) -> InboxFuture<'a, (Vec<InboxRecord>, u64, u64)> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let unread = guard
            .iter()
            .filter(|n| n.user_id == user_id && n.read_at_unix.is_none())
            .count() as u64;
        let needle = filter.q.as_deref().map(str::to_lowercase);
        let mut rows: Vec<InboxRecord> = guard
            .iter()
            .filter(|n| n.user_id == user_id)
            .filter(|n| !filter.unread_only || n.read_at_unix.is_none())
            .filter(|n| {
                filter
                    .category
                    .as_deref()
                    .map(|c| effective_category(&n.category) == c)
                    .unwrap_or(true)
            })
            .filter(|n| {
                needle.as_deref().is_none_or(|q| {
                    n.title.to_lowercase().contains(q) || n.body.to_lowercase().contains(q)
                })
            })
            .cloned()
            .collect();
        rows.sort_by(|a, b| {
            b.created_at_unix
                .cmp(&a.created_at_unix)
                .then_with(|| b.id.cmp(&a.id))
        });
        let total = rows.len() as u64;
        let items = rows
            .into_iter()
            .skip(filter.offset as usize)
            .take(filter.limit as usize)
            .collect();
        Box::pin(async move { Ok((items, total, unread)) })
    }

    fn category_counts<'a>(&'a self, user_id: &'a str) -> InboxFuture<'a, Vec<InboxCategoryCount>> {
        let mut counts: BTreeMap<String, (u64, u64)> = BTreeMap::new();
        for n in self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|n| n.user_id == user_id)
        {
            let entry = counts
                .entry(effective_category(&n.category).to_string())
                .or_insert((0, 0));
            entry.0 += 1;
            if n.read_at_unix.is_none() {
                entry.1 += 1;
            }
        }
        let rows = counts
            .into_iter()
            .map(|(category, (total, unread))| InboxCategoryCount {
                category,
                total,
                unread,
            })
            .collect();
        Box::pin(async move { Ok(rows) })
    }

    fn delete<'a>(&'a self, user_id: &'a str, ids: &'a [String]) -> InboxFuture<'a, u64> {
        if ids.is_empty() {
            return Box::pin(async { Ok(0) });
        }
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let before = guard.len();
        guard.retain(|n| !(n.user_id == user_id && ids.contains(&n.id)));
        let removed = (before - guard.len()) as u64;
        Box::pin(async move { Ok(removed) })
    }

    fn clear_read<'a>(&'a self, user_id: &'a str) -> InboxFuture<'a, u64> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let before = guard.len();
        guard.retain(|n| !(n.user_id == user_id && n.read_at_unix.is_some()));
        let removed = (before - guard.len()) as u64;
        Box::pin(async move { Ok(removed) })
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

    fn mark_unread<'a>(&'a self, user_id: &'a str, ids: &'a [String]) -> InboxFuture<'a, u64> {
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
    use super::{InboxCategoryCount, InboxFilter, InboxFuture, InboxRecord, InboxStore};
    use crate::escape_like_pattern;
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

        fn create_if_absent<'a>(&'a self, record: InboxRecord) -> InboxFuture<'a, bool> {
            Box::pin(async move {
                let result = sqlx::query(
                    "INSERT INTO forge_notifications
                       (id, user_id, title, body, level, link, category, campaign_id,
                        source_module, read_at, created_at)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)
                     ON CONFLICT (id) DO NOTHING",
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
                Ok(result.rows_affected() > 0)
            })
        }

        fn page<'a>(
            &'a self,
            user_id: &'a str,
            filter: InboxFilter,
        ) -> InboxFuture<'a, (Vec<InboxRecord>, u64, u64)> {
            Box::pin(async move {
                let pattern = filter
                    .q
                    .as_deref()
                    .map(|q| format!("%{}%", escape_like_pattern(q)));
                let (total,): (i64,) = sqlx::query_as(
                    "SELECT COUNT(*)
                     FROM forge_notifications
                     WHERE user_id = $1
                       AND ($2::text IS NULL OR category = $2)
                       AND ($3::text IS NULL
                            OR title ILIKE $3 ESCAPE '\\'
                            OR body ILIKE $3 ESCAPE '\\')
                       AND ($4 = FALSE OR read_at IS NULL)",
                )
                .bind(user_id)
                .bind(&filter.category)
                .bind(&pattern)
                .bind(filter.unread_only)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                let (unread,): (i64,) = sqlx::query_as(
                    "SELECT COUNT(*) FILTER (WHERE read_at IS NULL)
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
                     WHERE user_id = $1
                       AND ($2::text IS NULL OR category = $2)
                       AND ($3::text IS NULL
                            OR title ILIKE $3 ESCAPE '\\'
                            OR body ILIKE $3 ESCAPE '\\')
                       AND ($4 = FALSE OR read_at IS NULL)
                     ORDER BY created_at DESC, id DESC
                     LIMIT $5 OFFSET $6",
                )
                .bind(user_id)
                .bind(&filter.category)
                .bind(&pattern)
                .bind(filter.unread_only)
                .bind(filter.limit as i64)
                .bind(filter.offset as i64)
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

        fn category_counts<'a>(
            &'a self,
            user_id: &'a str,
        ) -> InboxFuture<'a, Vec<InboxCategoryCount>> {
            Box::pin(async move {
                let rows: Vec<(String, i64, i64)> = sqlx::query_as(
                    "SELECT COALESCE(NULLIF(category, ''), 'system'),
                            COUNT(*),
                            COUNT(*) FILTER (WHERE read_at IS NULL)
                     FROM forge_notifications
                     WHERE user_id = $1
                     GROUP BY 1
                     ORDER BY 1",
                )
                .bind(user_id)
                .fetch_all(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(rows
                    .into_iter()
                    .map(|(category, total, unread)| InboxCategoryCount {
                        category,
                        total: total.max(0) as u64,
                        unread: unread.max(0) as u64,
                    })
                    .collect())
            })
        }

        fn delete<'a>(&'a self, user_id: &'a str, ids: &'a [String]) -> InboxFuture<'a, u64> {
            Box::pin(async move {
                if ids.is_empty() {
                    return Ok(0);
                }
                let result = sqlx::query(
                    "DELETE FROM forge_notifications WHERE user_id = $1 AND id = ANY($2)",
                )
                .bind(user_id)
                .bind(ids)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(result.rows_affected())
            })
        }

        fn clear_read<'a>(&'a self, user_id: &'a str) -> InboxFuture<'a, u64> {
            Box::pin(async move {
                let result = sqlx::query(
                    "DELETE FROM forge_notifications WHERE user_id = $1 AND read_at IS NOT NULL",
                )
                .bind(user_id)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(result.rows_affected())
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

        fn mark_unread<'a>(&'a self, user_id: &'a str, ids: &'a [String]) -> InboxFuture<'a, u64> {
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
        let (rows, total, unread) = store.page("alice", InboxFilter::page(0, 10)).await.unwrap();
        assert_eq!(total, 2);
        assert_eq!(unread, 2);
        assert_eq!(rows[0].title, "new");
    }

    #[tokio::test]
    async fn category_search_counts_and_purge() {
        let store = MemoryInboxStore::new();
        let mut security = InboxRecord::new("alice", "New login", "from Shenzhen", 10);
        security.category = "security".into();
        store.create(security).await.unwrap();
        store
            .create(InboxRecord::new("alice", "Welcome", "hello world", 20))
            .await
            .unwrap();
        store
            .create(InboxRecord::new("bob", "Other", "hello", 30))
            .await
            .unwrap();

        let counts = store.category_counts("alice").await.unwrap();
        assert_eq!(counts.len(), 2);
        assert_eq!(
            counts
                .iter()
                .find(|c| c.category == "security")
                .filter(|c| c.total == 1 && c.unread == 1)
                .map(|c| c.category.clone()),
            Some("security".to_string())
        );

        let (rows, total, _) = store
            .page(
                "alice",
                InboxFilter::page(0, 10)
                    .with_category("security")
                    .with_search("shENz"),
            )
            .await
            .unwrap();
        assert_eq!(total, 1);
        assert_eq!(rows[0].title, "New login");

        assert_eq!(
            store
                .mark_read("alice", &[rows[0].id.clone()], 40)
                .await
                .unwrap(),
            1
        );
        assert_eq!(store.clear_read("alice").await.unwrap(), 1);
        let (_, total, unread) = store.page("alice", InboxFilter::page(0, 10)).await.unwrap();
        assert_eq!((total, unread), (1, 1));

        let (_, _, _) = store.page("bob", InboxFilter::page(0, 10)).await.unwrap();
        assert_eq!(
            store
                .delete(
                    "bob",
                    &[
                        store.page("bob", InboxFilter::page(0, 10)).await.unwrap().0[0]
                            .id
                            .clone()
                    ]
                )
                .await
                .unwrap(),
            1
        );
        assert_eq!(
            store.page("bob", InboxFilter::page(0, 10)).await.unwrap().1,
            0
        );
    }
}
