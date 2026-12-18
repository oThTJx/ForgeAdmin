//! Per-user inbox backed by `forge_notifications` (host-owned table + additive columns).

use forge_module_messaging_api::{InboxDataScope, InboxMessage, Recipient, RecipientKind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use uuid::Uuid;

pub type InboxFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

fn default_operator_kind() -> String {
    RecipientKind::Operator.as_str().into()
}

fn single_tenant_id() -> String {
    forge_kernel::core::SINGLE_TENANT_ID.to_string()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InboxRecord {
    pub id: String,
    /// Resource domain: deployment (platform) or tenant.
    #[serde(default)]
    pub data_scope: InboxDataScope,
    /// Owning tenant when `data_scope=tenant`. Empty for deployment rows.
    #[serde(default = "single_tenant_id")]
    pub tenant_id: String,
    pub user_id: String,
    #[serde(default = "default_operator_kind")]
    pub recipient_kind: String,
    pub title: String,
    pub body: String,
    pub level: String,
    pub link: Option<String>,
    pub category: String,
    pub campaign_id: Option<String>,
    pub source_module: Option<String>,
    pub read_at_unix: Option<u64>,
    pub created_at_unix: u64,
    /// Assigned on create (memory counter / DB `nextval`). `0` means unset.
    #[serde(default)]
    pub seq: i64,
}

impl InboxRecord {
    pub fn new(
        recipient: &Recipient,
        title: impl Into<String>,
        body: impl Into<String>,
        now: u64,
    ) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            data_scope: recipient.data_scope,
            tenant_id: recipient.tenant_id.clone(),
            user_id: recipient.id.clone(),
            recipient_kind: recipient.kind.as_str().into(),
            title: title.into(),
            body: body.into(),
            level: "info".into(),
            link: None,
            category: "system".into(),
            campaign_id: None,
            source_module: None,
            read_at_unix: None,
            created_at_unix: now,
            seq: 0,
        }
    }

    pub fn recipient(&self) -> Recipient {
        Recipient {
            kind: RecipientKind::parse(&self.recipient_kind),
            id: self.user_id.clone(),
            data_scope: self.data_scope,
            tenant_id: self.tenant_id.clone(),
        }
    }

    fn matches(&self, recipient: &Recipient) -> bool {
        self.user_id == recipient.id
            && self.recipient_kind == recipient.kind.as_str()
            && self.data_scope == recipient.data_scope
            && self.tenant_id == recipient.tenant_id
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
            data_scope: self.data_scope,
            tenant_id: self.tenant_id,
            user_id: self.user_id,
            recipient_kind: self.recipient_kind,
            title: self.title,
            body: self.body,
            level: self.level,
            link: self.link,
            category: self.category,
            campaign_id: self.campaign_id,
            source_module: self.source_module,
            read_at_unix: self.read_at_unix,
            created_at_unix: self.created_at_unix,
            seq: self.seq,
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

/// Rows with an empty category are treated as `system` everywhere.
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
    /// Insert once by id. Returns `Some(seq)` when inserted, `None` when the id already exists.
    fn create_if_absent<'a>(&'a self, record: InboxRecord) -> InboxFuture<'a, Option<i64>>;
    /// Single-row fetch with recipient predicate (404-safe; no existence oracle).
    fn get<'a>(
        &'a self,
        recipient: &'a Recipient,
        id: &'a str,
    ) -> InboxFuture<'a, Option<InboxRecord>>;
    /// Filtered page. Returns `(rows, filtered_total, unread_total)` where
    /// `unread_total` spans all of the recipient's messages (badge / clear-read state).
    fn page<'a>(
        &'a self,
        recipient: &'a Recipient,
        filter: InboxFilter,
    ) -> InboxFuture<'a, (Vec<InboxRecord>, u64, u64)>;
    /// Cursor catch-up: rows with `seq > after_seq` (default 0), ordered `seq ASC`.
    fn list_since<'a>(
        &'a self,
        recipient: &'a Recipient,
        after_seq: Option<i64>,
        limit: u32,
    ) -> InboxFuture<'a, Vec<InboxRecord>>;
    /// Per-category totals + unread for the recipient (message-center tabs / badges).
    fn unread_counts<'a>(
        &'a self,
        recipient: &'a Recipient,
    ) -> InboxFuture<'a, Vec<InboxCategoryCount>>;
    fn mark_read<'a>(
        &'a self,
        recipient: &'a Recipient,
        ids: &'a [String],
        now: u64,
    ) -> InboxFuture<'a, u64>;
    fn mark_unread<'a>(
        &'a self,
        recipient: &'a Recipient,
        ids: &'a [String],
    ) -> InboxFuture<'a, u64>;
    fn mark_all_read<'a>(&'a self, recipient: &'a Recipient, now: u64) -> InboxFuture<'a, u64>;
    /// Permanently remove selected rows owned by the recipient.
    fn delete<'a>(&'a self, recipient: &'a Recipient, ids: &'a [String]) -> InboxFuture<'a, u64>;
    /// Permanently remove every read row owned by the recipient.
    fn clear_read<'a>(&'a self, recipient: &'a Recipient) -> InboxFuture<'a, u64>;
    /// Transfer selected inbox rows to another recipient (ops assign; same kind).
    fn assign<'a>(
        &'a self,
        from: &'a Recipient,
        ids: &'a [String],
        to: &'a Recipient,
    ) -> InboxFuture<'a, u64>;
}

#[derive(Default)]
struct MemoryInboxInner {
    next_seq: i64,
    rows: Vec<InboxRecord>,
}

#[derive(Default)]
pub struct MemoryInboxStore {
    inner: Mutex<MemoryInboxInner>,
}

impl MemoryInboxStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn assign_seq(inner: &mut MemoryInboxInner, mut record: InboxRecord) -> InboxRecord {
        if record.seq <= 0 {
            inner.next_seq += 1;
            record.seq = inner.next_seq;
        } else if record.seq > inner.next_seq {
            inner.next_seq = record.seq;
        }
        record
    }
}

impl InboxStore for MemoryInboxStore {
    fn create<'a>(&'a self, record: InboxRecord) -> InboxFuture<'a, ()> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let record = Self::assign_seq(&mut guard, record);
        guard.rows.push(record);
        Box::pin(async { Ok(()) })
    }

    fn create_if_absent<'a>(&'a self, record: InboxRecord) -> InboxFuture<'a, Option<i64>> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if guard.rows.iter().any(|existing| existing.id == record.id) {
            return Box::pin(async { Ok(None) });
        }
        let record = Self::assign_seq(&mut guard, record);
        let seq = record.seq;
        guard.rows.push(record);
        Box::pin(async move { Ok(Some(seq)) })
    }

    fn get<'a>(
        &'a self,
        recipient: &'a Recipient,
        id: &'a str,
    ) -> InboxFuture<'a, Option<InboxRecord>> {
        let found = self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .rows
            .iter()
            .find(|n| n.matches(recipient) && n.id == id)
            .cloned();
        Box::pin(async move { Ok(found) })
    }

    fn page<'a>(
        &'a self,
        recipient: &'a Recipient,
        filter: InboxFilter,
    ) -> InboxFuture<'a, (Vec<InboxRecord>, u64, u64)> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let unread = guard
            .rows
            .iter()
            .filter(|n| n.matches(recipient) && n.read_at_unix.is_none())
            .count() as u64;
        let needle = filter.q.as_deref().map(str::to_lowercase);
        let mut rows: Vec<InboxRecord> = guard
            .rows
            .iter()
            .filter(|n| n.matches(recipient))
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

    fn list_since<'a>(
        &'a self,
        recipient: &'a Recipient,
        after_seq: Option<i64>,
        limit: u32,
    ) -> InboxFuture<'a, Vec<InboxRecord>> {
        let after = after_seq.unwrap_or(0);
        let limit = limit.max(1) as usize;
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows: Vec<InboxRecord> = guard
            .rows
            .iter()
            .filter(|n| n.matches(recipient) && n.seq > after)
            .cloned()
            .collect();
        rows.sort_by(|a, b| a.seq.cmp(&b.seq).then_with(|| a.id.cmp(&b.id)));
        rows.truncate(limit);
        Box::pin(async move { Ok(rows) })
    }

    fn unread_counts<'a>(
        &'a self,
        recipient: &'a Recipient,
    ) -> InboxFuture<'a, Vec<InboxCategoryCount>> {
        let mut counts: BTreeMap<String, (u64, u64)> = BTreeMap::new();
        for n in self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .rows
            .iter()
            .filter(|n| n.matches(recipient))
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

    fn delete<'a>(&'a self, recipient: &'a Recipient, ids: &'a [String]) -> InboxFuture<'a, u64> {
        if ids.is_empty() {
            return Box::pin(async { Ok(0) });
        }
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let before = guard.rows.len();
        guard
            .rows
            .retain(|n| !(n.matches(recipient) && ids.contains(&n.id)));
        let removed = (before - guard.rows.len()) as u64;
        Box::pin(async move { Ok(removed) })
    }

    fn clear_read<'a>(&'a self, recipient: &'a Recipient) -> InboxFuture<'a, u64> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let before = guard.rows.len();
        guard
            .rows
            .retain(|n| !(n.matches(recipient) && n.read_at_unix.is_some()));
        let removed = (before - guard.rows.len()) as u64;
        Box::pin(async move { Ok(removed) })
    }

    fn mark_read<'a>(
        &'a self,
        recipient: &'a Recipient,
        ids: &'a [String],
        now: u64,
    ) -> InboxFuture<'a, u64> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut updated = 0;
        for n in guard.rows.iter_mut() {
            if n.matches(recipient) && n.read_at_unix.is_none() && ids.contains(&n.id) {
                n.read_at_unix = Some(now);
                updated += 1;
            }
        }
        Box::pin(async move { Ok(updated) })
    }

    fn mark_unread<'a>(
        &'a self,
        recipient: &'a Recipient,
        ids: &'a [String],
    ) -> InboxFuture<'a, u64> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut updated = 0;
        for n in guard.rows.iter_mut() {
            if n.matches(recipient) && n.read_at_unix.is_some() && ids.contains(&n.id) {
                n.read_at_unix = None;
                updated += 1;
            }
        }
        Box::pin(async move { Ok(updated) })
    }

    fn mark_all_read<'a>(&'a self, recipient: &'a Recipient, now: u64) -> InboxFuture<'a, u64> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut updated = 0;
        for n in guard.rows.iter_mut() {
            if n.matches(recipient) && n.read_at_unix.is_none() {
                n.read_at_unix = Some(now);
                updated += 1;
            }
        }
        Box::pin(async move { Ok(updated) })
    }

    fn assign<'a>(
        &'a self,
        from: &'a Recipient,
        ids: &'a [String],
        to: &'a Recipient,
    ) -> InboxFuture<'a, u64> {
        if from.kind != to.kind
            || from.id == to.id
            || to.id.is_empty()
            || from.data_scope != to.data_scope
            || from.tenant_id != to.tenant_id
            || ids.is_empty()
        {
            return Box::pin(async { Ok(0) });
        }
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut updated = 0;
        for n in guard.rows.iter_mut() {
            if n.matches(from) && ids.contains(&n.id) {
                n.user_id = to.id.clone();
                n.recipient_kind = to.kind.as_str().into();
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
    use forge_module_messaging_api::{InboxDataScope, Recipient};

    type Row = (
        String,
        String,
        String,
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
        i64,
    );

    fn row_to_record(r: Row) -> InboxRecord {
        let (
            id,
            data_scope,
            tenant_id,
            user_id,
            recipient_kind,
            title,
            body,
            level,
            link,
            category,
            campaign_id,
            source_module,
            read_at,
            created_at,
            seq,
        ) = r;
        InboxRecord {
            id,
            data_scope: InboxDataScope::parse_or_tenant(&data_scope),
            tenant_id,
            user_id,
            recipient_kind,
            title,
            body,
            level,
            link,
            category: category.unwrap_or_else(|| "system".into()),
            campaign_id,
            source_module,
            read_at_unix: read_at.map(|v| v.max(0) as u64),
            created_at_unix: created_at.max(0) as u64,
            seq,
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
                       (id, data_scope, tenant_id, user_id, recipient_kind, title, body, level, link, category,
                        campaign_id, source_module, read_at, created_at)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)",
                )
                .bind(&record.id)
                .bind(record.data_scope.as_str())
                .bind(&record.tenant_id)
                .bind(&record.user_id)
                .bind(&record.recipient_kind)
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

        fn create_if_absent<'a>(&'a self, record: InboxRecord) -> InboxFuture<'a, Option<i64>> {
            Box::pin(async move {
                let seq: Option<(i64,)> = sqlx::query_as(
                    "INSERT INTO forge_notifications
                       (id, data_scope, tenant_id, user_id, recipient_kind, title, body, level, link, category,
                        campaign_id, source_module, read_at, created_at)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)
                     ON CONFLICT (id) DO NOTHING
                     RETURNING seq",
                )
                .bind(&record.id)
                .bind(record.data_scope.as_str())
                .bind(&record.tenant_id)
                .bind(&record.user_id)
                .bind(&record.recipient_kind)
                .bind(&record.title)
                .bind(&record.body)
                .bind(&record.level)
                .bind(&record.link)
                .bind(&record.category)
                .bind(&record.campaign_id)
                .bind(&record.source_module)
                .bind(record.read_at_unix.map(|v| v as i64))
                .bind(record.created_at_unix as i64)
                .fetch_optional(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(seq.map(|(s,)| s))
            })
        }

        fn get<'a>(
            &'a self,
            recipient: &'a Recipient,
            id: &'a str,
        ) -> InboxFuture<'a, Option<InboxRecord>> {
            Box::pin(async move {
                let row = sqlx::query_as::<_, Row>(
                    "SELECT id, data_scope, tenant_id, user_id, recipient_kind, title, body, level, link,
                            category, campaign_id, source_module, read_at, created_at, seq
                     FROM forge_notifications
                     WHERE recipient_kind = $1 AND user_id = $2 AND id = $3
                       AND data_scope = $4 AND tenant_id = $5",
                )
                .bind(recipient.kind.as_str())
                .bind(&recipient.id)
                .bind(id)
                .bind(recipient.data_scope.as_str())
                .bind(&recipient.tenant_id)
                .fetch_optional(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(row.map(row_to_record))
            })
        }

        fn page<'a>(
            &'a self,
            recipient: &'a Recipient,
            filter: InboxFilter,
        ) -> InboxFuture<'a, (Vec<InboxRecord>, u64, u64)> {
            Box::pin(async move {
                let pattern = filter
                    .q
                    .as_deref()
                    .map(|q| format!("%{}%", escape_like_pattern(q)));
                let kind = recipient.kind.as_str();
                let (total,): (i64,) = sqlx::query_as(
                    "SELECT COUNT(*)
                     FROM forge_notifications
                     WHERE recipient_kind = $1 AND user_id = $2
                       AND data_scope = $3 AND tenant_id = $4
                       AND ($5::text IS NULL OR category = $5)
                       AND ($6::text IS NULL
                            OR title ILIKE $6 ESCAPE '\\'
                            OR body ILIKE $6 ESCAPE '\\')
                       AND ($7 = FALSE OR read_at IS NULL)",
                )
                .bind(kind)
                .bind(&recipient.id)
                .bind(recipient.data_scope.as_str())
                .bind(&recipient.tenant_id)
                .bind(&filter.category)
                .bind(&pattern)
                .bind(filter.unread_only)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                let (unread,): (i64,) = sqlx::query_as(
                    "SELECT COUNT(*) FILTER (WHERE read_at IS NULL)
                     FROM forge_notifications
                     WHERE recipient_kind = $1 AND user_id = $2
                       AND data_scope = $3 AND tenant_id = $4",
                )
                .bind(kind)
                .bind(&recipient.id)
                .bind(recipient.data_scope.as_str())
                .bind(&recipient.tenant_id)
                .fetch_one(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                let rows = sqlx::query_as::<_, Row>(
                    "SELECT id, data_scope, tenant_id, user_id, recipient_kind, title, body, level, link,
                            category, campaign_id, source_module, read_at, created_at, seq
                     FROM forge_notifications
                     WHERE recipient_kind = $1 AND user_id = $2
                       AND data_scope = $3 AND tenant_id = $4
                       AND ($5::text IS NULL OR category = $5)
                       AND ($6::text IS NULL
                            OR title ILIKE $6 ESCAPE '\\'
                            OR body ILIKE $6 ESCAPE '\\')
                       AND ($7 = FALSE OR read_at IS NULL)
                     ORDER BY created_at DESC, id DESC
                     LIMIT $8 OFFSET $9",
                )
                .bind(kind)
                .bind(&recipient.id)
                .bind(recipient.data_scope.as_str())
                .bind(&recipient.tenant_id)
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

        fn list_since<'a>(
            &'a self,
            recipient: &'a Recipient,
            after_seq: Option<i64>,
            limit: u32,
        ) -> InboxFuture<'a, Vec<InboxRecord>> {
            Box::pin(async move {
                let after = after_seq.unwrap_or(0);
                let limit = limit.max(1) as i64;
                let rows = sqlx::query_as::<_, Row>(
                    "SELECT id, data_scope, tenant_id, user_id, recipient_kind, title, body, level, link,
                            category, campaign_id, source_module, read_at, created_at, seq
                     FROM forge_notifications
                     WHERE recipient_kind = $1 AND user_id = $2
                       AND data_scope = $3 AND tenant_id = $4 AND seq > $5
                     ORDER BY seq ASC
                     LIMIT $6",
                )
                .bind(recipient.kind.as_str())
                .bind(&recipient.id)
                .bind(recipient.data_scope.as_str())
                .bind(&recipient.tenant_id)
                .bind(after)
                .bind(limit)
                .fetch_all(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(rows.into_iter().map(row_to_record).collect())
            })
        }

        fn unread_counts<'a>(
            &'a self,
            recipient: &'a Recipient,
        ) -> InboxFuture<'a, Vec<InboxCategoryCount>> {
            Box::pin(async move {
                let rows: Vec<(String, i64, i64)> = sqlx::query_as(
                    "SELECT COALESCE(NULLIF(category, ''), 'system'),
                            COUNT(*),
                            COUNT(*) FILTER (WHERE read_at IS NULL)
                     FROM forge_notifications
                     WHERE recipient_kind = $1 AND user_id = $2
                       AND data_scope = $3 AND tenant_id = $4
                     GROUP BY 1
                     ORDER BY 1",
                )
                .bind(recipient.kind.as_str())
                .bind(&recipient.id)
                .bind(recipient.data_scope.as_str())
                .bind(&recipient.tenant_id)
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

        fn delete<'a>(
            &'a self,
            recipient: &'a Recipient,
            ids: &'a [String],
        ) -> InboxFuture<'a, u64> {
            Box::pin(async move {
                if ids.is_empty() {
                    return Ok(0);
                }
                let result = sqlx::query(
                    "DELETE FROM forge_notifications
                     WHERE recipient_kind = $1 AND user_id = $2
                       AND data_scope = $3 AND tenant_id = $4
                       AND id = ANY($5)",
                )
                .bind(recipient.kind.as_str())
                .bind(&recipient.id)
                .bind(recipient.data_scope.as_str())
                .bind(&recipient.tenant_id)
                .bind(ids)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(result.rows_affected())
            })
        }

        fn clear_read<'a>(&'a self, recipient: &'a Recipient) -> InboxFuture<'a, u64> {
            Box::pin(async move {
                let result = sqlx::query(
                    "DELETE FROM forge_notifications
                     WHERE recipient_kind = $1 AND user_id = $2
                       AND data_scope = $3 AND tenant_id = $4
                       AND read_at IS NOT NULL",
                )
                .bind(recipient.kind.as_str())
                .bind(&recipient.id)
                .bind(recipient.data_scope.as_str())
                .bind(&recipient.tenant_id)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(result.rows_affected())
            })
        }

        fn mark_read<'a>(
            &'a self,
            recipient: &'a Recipient,
            ids: &'a [String],
            now: u64,
        ) -> InboxFuture<'a, u64> {
            Box::pin(async move {
                if ids.is_empty() {
                    return Ok(0);
                }
                let result = sqlx::query(
                    "UPDATE forge_notifications SET read_at = $5
                     WHERE recipient_kind = $1 AND user_id = $2
                       AND data_scope = $3 AND tenant_id = $4
                       AND read_at IS NULL AND id = ANY($6)",
                )
                .bind(recipient.kind.as_str())
                .bind(&recipient.id)
                .bind(recipient.data_scope.as_str())
                .bind(&recipient.tenant_id)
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
            recipient: &'a Recipient,
            ids: &'a [String],
        ) -> InboxFuture<'a, u64> {
            Box::pin(async move {
                if ids.is_empty() {
                    return Ok(0);
                }
                let result = sqlx::query(
                    "UPDATE forge_notifications SET read_at = NULL
                     WHERE recipient_kind = $1 AND user_id = $2
                       AND data_scope = $3 AND tenant_id = $4
                       AND read_at IS NOT NULL AND id = ANY($5)",
                )
                .bind(recipient.kind.as_str())
                .bind(&recipient.id)
                .bind(recipient.data_scope.as_str())
                .bind(&recipient.tenant_id)
                .bind(ids)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(result.rows_affected())
            })
        }

        fn mark_all_read<'a>(&'a self, recipient: &'a Recipient, now: u64) -> InboxFuture<'a, u64> {
            Box::pin(async move {
                let result = sqlx::query(
                    "UPDATE forge_notifications SET read_at = $5
                     WHERE recipient_kind = $1 AND user_id = $2
                       AND data_scope = $3 AND tenant_id = $4
                       AND read_at IS NULL",
                )
                .bind(recipient.kind.as_str())
                .bind(&recipient.id)
                .bind(recipient.data_scope.as_str())
                .bind(&recipient.tenant_id)
                .bind(now as i64)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(result.rows_affected())
            })
        }

        fn assign<'a>(
            &'a self,
            from: &'a Recipient,
            ids: &'a [String],
            to: &'a Recipient,
        ) -> InboxFuture<'a, u64> {
            Box::pin(async move {
                if from.kind != to.kind
                    || from.id == to.id
                    || to.id.is_empty()
                    || from.data_scope != to.data_scope
                    || from.tenant_id != to.tenant_id
                    || ids.is_empty()
                {
                    return Ok(0);
                }
                let result = sqlx::query(
                    "UPDATE forge_notifications
                     SET user_id = $5, recipient_kind = $6
                     WHERE recipient_kind = $1 AND user_id = $2
                       AND data_scope = $3 AND tenant_id = $4
                       AND id = ANY($7)",
                )
                .bind(from.kind.as_str())
                .bind(&from.id)
                .bind(from.data_scope.as_str())
                .bind(&from.tenant_id)
                .bind(&to.id)
                .bind(to.kind.as_str())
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
            .create(InboxRecord::new(
                &Recipient::operator("alice"),
                "old",
                "body",
                10,
            ))
            .await
            .unwrap();
        store
            .create(InboxRecord::new(
                &Recipient::operator("alice"),
                "new",
                "body",
                20,
            ))
            .await
            .unwrap();
        store
            .create(InboxRecord::new(
                &Recipient::operator("bob"),
                "other",
                "body",
                30,
            ))
            .await
            .unwrap();
        let (rows, total, unread) = store
            .page(&Recipient::operator("alice"), InboxFilter::page(0, 10))
            .await
            .unwrap();
        assert_eq!(total, 2);
        assert_eq!(unread, 2);
        assert_eq!(rows[0].title, "new");
    }

    #[tokio::test]
    async fn category_search_counts_and_purge() {
        let store = MemoryInboxStore::new();
        let mut security = InboxRecord::new(
            &Recipient::operator("alice"),
            "New login",
            "from Shenzhen",
            10,
        );
        security.category = "security".into();
        store.create(security).await.unwrap();
        store
            .create(InboxRecord::new(
                &Recipient::operator("alice"),
                "Welcome",
                "hello world",
                20,
            ))
            .await
            .unwrap();
        store
            .create(InboxRecord::new(
                &Recipient::operator("bob"),
                "Other",
                "hello",
                30,
            ))
            .await
            .unwrap();

        let counts = store
            .unread_counts(&Recipient::operator("alice"))
            .await
            .unwrap();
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
                &Recipient::operator("alice"),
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
                .mark_read(&Recipient::operator("alice"), &[rows[0].id.clone()], 40)
                .await
                .unwrap(),
            1
        );
        assert_eq!(
            store
                .clear_read(&Recipient::operator("alice"))
                .await
                .unwrap(),
            1
        );
        let (_, total, unread) = store
            .page(&Recipient::operator("alice"), InboxFilter::page(0, 10))
            .await
            .unwrap();
        assert_eq!((total, unread), (1, 1));

        let (_, _, _) = store
            .page(&Recipient::operator("bob"), InboxFilter::page(0, 10))
            .await
            .unwrap();
        assert_eq!(
            store
                .delete(
                    &Recipient::operator("bob"),
                    &[store
                        .page(&Recipient::operator("bob"), InboxFilter::page(0, 10))
                        .await
                        .unwrap()
                        .0[0]
                        .id
                        .clone()]
                )
                .await
                .unwrap(),
            1
        );
        assert_eq!(
            store
                .page(&Recipient::operator("bob"), InboxFilter::page(0, 10))
                .await
                .unwrap()
                .1,
            0
        );
    }

    #[tokio::test]
    async fn inbox_rows_are_isolated_by_data_scope() {
        let store = MemoryInboxStore::new();
        store
            .create(InboxRecord::new(
                &Recipient::operator_deployment("ops"),
                "platform",
                "body",
                1,
            ))
            .await
            .unwrap();
        store
            .create(InboxRecord::new(
                &Recipient::operator_in("tenant-a", "ops"),
                "tenant",
                "body",
                2,
            ))
            .await
            .unwrap();

        let (deploy, total, _) = store
            .page(
                &Recipient::operator_deployment("ops"),
                InboxFilter::page(0, 10),
            )
            .await
            .unwrap();
        assert_eq!(total, 1);
        assert_eq!(deploy[0].title, "platform");
        assert_eq!(deploy[0].data_scope, InboxDataScope::Deployment);

        let (tenant, total, _) = store
            .page(
                &Recipient::operator_in("tenant-a", "ops"),
                InboxFilter::page(0, 10),
            )
            .await
            .unwrap();
        assert_eq!(total, 1);
        assert_eq!(tenant[0].title, "tenant");
        assert_eq!(tenant[0].data_scope, InboxDataScope::Tenant);
    }
}
