//! Content domain: pages, banners and announcements.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum CmsError {
    #[error("not found")]
    NotFound,
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("invalid: {0}")]
    Invalid(String),
    #[error("storage: {0}")]
    Storage(String),
}

pub type CmsResult<T> = Result<T, CmsError>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Content {
    pub id: String,
    pub kind: String,
    pub slug: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_url: Option<String>,
    pub sort: i32,
    pub status: String,
    pub starts_at_unix_ms: u64,
    pub ends_at_unix_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    /// Stable TenantProduct instance owning this content row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant_product_id: Option<String>,
    pub version: u64,
    pub created_at_unix_ms: u64,
    pub updated_at_unix_ms: u64,
}

#[derive(Debug, Clone, Default)]
pub struct ContentFilter {
    pub kind: Option<String>,
    pub status: Option<String>,
    pub query: Option<String>,
    pub tenant_id: Option<String>,
    pub published_only: bool,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[async_trait]
pub trait ContentStore: Send + Sync {
    async fn list(&self, filter: ContentFilter) -> CmsResult<Vec<Content>>;
    async fn count(&self, filter: &ContentFilter) -> CmsResult<u64>;
    async fn get(&self, id: &str) -> CmsResult<Option<Content>>;
    async fn get_published(
        &self,
        tenant_id: Option<&str>,
        kind: &str,
        slug: &str,
        now_ms: u64,
    ) -> CmsResult<Option<Content>>;
    async fn upsert(&self, content: Content, actor: &str) -> CmsResult<Content>;
    async fn set_status(&self, id: &str, status: &str, actor: &str) -> CmsResult<Content>;
    async fn delete(&self, id: &str) -> CmsResult<()>;
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

pub fn validate_kind(raw: &str) -> CmsResult<String> {
    let kind = raw.trim().to_ascii_lowercase();
    match kind.as_str() {
        "page" | "banner" | "announcement" => Ok(kind),
        _ => Err(CmsError::Invalid("invalid content kind".into())),
    }
}

pub fn validate_status(raw: &str) -> CmsResult<String> {
    let status = raw.trim().to_ascii_lowercase();
    match status.as_str() {
        "draft" | "published" | "archived" => Ok(status),
        _ => Err(CmsError::Invalid("invalid content status".into())),
    }
}

pub fn validate_slug(raw: &str) -> CmsResult<String> {
    let slug = raw.trim().to_ascii_lowercase();
    if slug.is_empty()
        || slug.len() > 64
        || !slug
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(CmsError::Invalid(
            "slug must be 1-64 lowercase letters/digits/-/_".into(),
        ));
    }
    Ok(slug)
}

fn published_at(content: &Content, now_ms: u64) -> bool {
    content.status == "published"
        && (content.starts_at_unix_ms == 0 || now_ms >= content.starts_at_unix_ms)
        && (content.ends_at_unix_ms == 0 || now_ms <= content.ends_at_unix_ms)
}

fn active_product_id() -> Option<String> {
    forge_kernel::core::current_tenant_product_id()
}

fn product_matches(content: &Content, product_id: Option<&str>) -> bool {
    match product_id {
        Some(product) => content.tenant_product_id.as_deref() == Some(product),
        None => content.tenant_product_id.is_none(),
    }
}

#[cfg(feature = "postgres")]
fn require_product_scope() -> CmsResult<String> {
    active_product_id().ok_or_else(|| CmsError::Invalid("tenant_product_required".into()))
}

#[derive(Default)]
pub struct MemoryContentStore {
    rows: Mutex<BTreeMap<String, Content>>,
}

impl MemoryContentStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn shared() -> Arc<dyn ContentStore> {
        Arc::new(Self::new())
    }
}

fn matches_filter(content: &Content, filter: &ContentFilter, now: u64) -> bool {
    filter
        .kind
        .as_deref()
        .map(|kind| content.kind == kind)
        .unwrap_or(true)
        && filter
            .status
            .as_deref()
            .map(|status| content.status == status)
            .unwrap_or(true)
        && filter
            .query
            .as_deref()
            .map(|query| {
                let query = query.to_lowercase();
                content.title.to_lowercase().contains(&query)
                    || content.slug.contains(&query)
                    || content
                        .body
                        .as_deref()
                        .is_some_and(|body| body.to_lowercase().contains(&query))
            })
            .unwrap_or(true)
        && filter
            .tenant_id
            .as_deref()
            .map(|tenant| content.tenant_id.as_deref() == Some(tenant))
            .unwrap_or(true)
        && product_matches(content, active_product_id().as_deref())
        && (!filter.published_only || published_at(content, now))
}

#[async_trait]
impl ContentStore for MemoryContentStore {
    async fn list(&self, filter: ContentFilter) -> CmsResult<Vec<Content>> {
        let now = now_ms();
        let rows = self.rows.lock().expect("cms");
        let mut out: Vec<Content> = rows
            .values()
            .filter(|content| matches_filter(content, &filter, now))
            .cloned()
            .collect();
        out.sort_by(|a, b| {
            a.sort
                .cmp(&b.sort)
                .then_with(|| b.created_at_unix_ms.cmp(&a.created_at_unix_ms))
        });
        let offset = filter.offset.unwrap_or(0).max(0) as usize;
        let limit = filter.limit.unwrap_or(i64::MAX).max(0) as usize;
        Ok(out.into_iter().skip(offset).take(limit).collect())
    }

    async fn count(&self, filter: &ContentFilter) -> CmsResult<u64> {
        let now = now_ms();
        Ok(self
            .rows
            .lock()
            .expect("cms")
            .values()
            .filter(|content| matches_filter(content, filter, now))
            .count() as u64)
    }

    async fn get(&self, id: &str) -> CmsResult<Option<Content>> {
        Ok(self.rows.lock().expect("cms").get(id).cloned())
    }

    async fn get_published(
        &self,
        tenant_id: Option<&str>,
        kind: &str,
        slug: &str,
        now_ms: u64,
    ) -> CmsResult<Option<Content>> {
        let Some(tenant) = tenant_id else {
            return Ok(None);
        };
        let product = active_product_id();
        let rows = self.rows.lock().expect("cms");
        Ok(rows
            .values()
            .find(|content| {
                content.kind == kind
                    && content.slug == slug
                    && content.tenant_id.as_deref() == Some(tenant)
                    && product_matches(content, product.as_deref())
                    && published_at(content, now_ms)
            })
            .cloned())
    }

    async fn upsert(&self, mut content: Content, _actor: &str) -> CmsResult<Content> {
        content.kind = validate_kind(&content.kind)?;
        content.slug = validate_slug(&content.slug)?;
        content.status = validate_status(&content.status)?;
        content.title = content.title.trim().to_string();
        if content.title.is_empty() {
            return Err(CmsError::Invalid("title required".into()));
        }
        if content.ends_at_unix_ms != 0 && content.ends_at_unix_ms <= content.starts_at_unix_ms {
            return Err(CmsError::Invalid("invalid content window".into()));
        }
        let product_id = content
            .tenant_product_id
            .clone()
            .or_else(active_product_id)
            .ok_or_else(|| CmsError::Invalid("tenant_product_required".into()))?;
        content.tenant_product_id = Some(product_id);
        let now = now_ms();
        let mut rows = self.rows.lock().expect("cms");
        if rows.values().any(|other| {
            other.id != content.id
                && other.kind == content.kind
                && other.slug == content.slug
                && other.tenant_id == content.tenant_id
                && other.tenant_product_id == content.tenant_product_id
        }) {
            return Err(CmsError::Conflict("content slug already exists".into()));
        }
        if content.id.is_empty() {
            content.id = format!("cms_{}", Uuid::new_v4().simple());
            content.version = 1;
            content.created_at_unix_ms = now;
        } else if let Some(existing) = rows.get(&content.id) {
            content.version = existing.version + 1;
            content.created_at_unix_ms = existing.created_at_unix_ms;
        } else {
            content.version = 1;
            content.created_at_unix_ms = now;
        }
        content.updated_at_unix_ms = now;
        rows.insert(content.id.clone(), content.clone());
        Ok(content)
    }

    async fn set_status(&self, id: &str, status: &str, _actor: &str) -> CmsResult<Content> {
        let status = validate_status(status)?;
        let mut rows = self.rows.lock().expect("cms");
        let content = rows.get_mut(id).ok_or(CmsError::NotFound)?;
        content.status = status;
        content.version += 1;
        content.updated_at_unix_ms = now_ms();
        Ok(content.clone())
    }

    async fn delete(&self, id: &str) -> CmsResult<()> {
        self.rows.lock().expect("cms").remove(id);
        Ok(())
    }
}

#[cfg(feature = "postgres")]
pub mod pg {
    use super::*;
    use forge_data_postgres::PgDatabase;
    use sqlx::{PgPool, Row};

    pub struct PgContentStore {
        db: PgDatabase,
    }

    impl PgContentStore {
        pub fn new(db: PgDatabase) -> Self {
            Self { db }
        }

        pub fn shared(db: PgDatabase) -> Arc<dyn ContentStore> {
            Arc::new(Self::new(db))
        }

        fn pool(&self) -> &PgPool {
            self.db.pool()
        }
    }

    fn map_err(error: sqlx::Error) -> CmsError {
        CmsError::Storage(error.to_string())
    }

    fn from_row(row: &sqlx::postgres::PgRow) -> Content {
        Content {
            id: row.get("id"),
            kind: row.get("kind"),
            slug: row.get("slug"),
            title: row.get("title"),
            body: row.get("body"),
            image_url: row.get("image_url"),
            link_url: row.get("link_url"),
            sort: row.get("sort"),
            status: row.get("status"),
            starts_at_unix_ms: row.get::<i64, _>("starts_at_unix_ms") as u64,
            ends_at_unix_ms: row.get::<i64, _>("ends_at_unix_ms") as u64,
            tenant_id: row.get("tenant_id"),
            tenant_product_id: Some(row.get::<String, _>("tenant_product_id")),
            version: row.get::<i64, _>("version") as u64,
            created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
            updated_at_unix_ms: row.get::<i64, _>("updated_at_unix_ms") as u64,
        }
    }

    #[async_trait]
    impl ContentStore for PgContentStore {
        async fn list(&self, filter: ContentFilter) -> CmsResult<Vec<Content>> {
            let now = now_ms() as i64;
            let rows = sqlx::query(
                "SELECT * FROM cms_content
                 WHERE ($1::text IS NULL OR kind=$1)
                   AND ($2::text IS NULL OR status=$2)
                   AND ($3::text IS NULL OR title ILIKE '%' || $3 || '%'
                        OR slug ILIKE '%' || $3 || '%'
                        OR COALESCE(body,'') ILIKE '%' || $3 || '%')
                   AND ($4::text IS NULL OR tenant_id=$4)
                   AND (NOT $5::bool OR (
                        status='published'
                        AND (starts_at_unix_ms = 0 OR starts_at_unix_ms <= $6)
                        AND (ends_at_unix_ms = 0 OR ends_at_unix_ms >= $6)
                   ))
                 ORDER BY sort ASC, created_at_unix_ms DESC
                 LIMIT $7 OFFSET $8",
            )
            .bind(&filter.kind)
            .bind(&filter.status)
            .bind(&filter.query)
            .bind(&filter.tenant_id)
            .bind(filter.published_only)
            .bind(now)
            .bind(filter.limit.unwrap_or(i64::MAX))
            .bind(filter.offset.unwrap_or(0))
            .fetch_all(self.pool())
            .await
            .map_err(map_err)?;
            Ok(rows.iter().map(from_row).collect())
        }

        async fn count(&self, filter: &ContentFilter) -> CmsResult<u64> {
            let now = now_ms() as i64;
            let row = sqlx::query(
                "SELECT COUNT(*)::bigint AS total FROM cms_content
                 WHERE ($1::text IS NULL OR kind=$1)
                   AND ($2::text IS NULL OR status=$2)
                   AND ($3::text IS NULL OR title ILIKE '%' || $3 || '%'
                        OR slug ILIKE '%' || $3 || '%'
                        OR COALESCE(body,'') ILIKE '%' || $3 || '%')
                   AND ($4::text IS NULL OR tenant_id=$4)
                   AND (NOT $5::bool OR (
                        status='published'
                        AND (starts_at_unix_ms = 0 OR starts_at_unix_ms <= $6)
                        AND (ends_at_unix_ms = 0 OR ends_at_unix_ms >= $6)
                   ))",
            )
            .bind(&filter.kind)
            .bind(&filter.status)
            .bind(&filter.query)
            .bind(&filter.tenant_id)
            .bind(filter.published_only)
            .bind(now)
            .fetch_one(self.pool())
            .await
            .map_err(map_err)?;
            Ok(row.get::<i64, _>("total") as u64)
        }

        async fn get(&self, id: &str) -> CmsResult<Option<Content>> {
            let row = sqlx::query("SELECT * FROM cms_content WHERE id=$1")
                .bind(id)
                .fetch_optional(self.pool())
                .await
                .map_err(map_err)?;
            Ok(row.as_ref().map(from_row))
        }

        async fn get_published(
            &self,
            tenant_id: Option<&str>,
            kind: &str,
            slug: &str,
            now_ms: u64,
        ) -> CmsResult<Option<Content>> {
            let Some(tenant) = tenant_id else {
                return Ok(None);
            };
            let product = require_product_scope()?;
            let row = sqlx::query(
                "SELECT * FROM cms_content
                 WHERE kind=$1 AND slug=$2 AND tenant_id=$3 AND tenant_product_id=$4
                   AND status='published'
                   AND (starts_at_unix_ms = 0 OR starts_at_unix_ms <= $5)
                   AND (ends_at_unix_ms = 0 OR ends_at_unix_ms >= $5)
                 LIMIT 1",
            )
            .bind(kind)
            .bind(slug)
            .bind(tenant)
            .bind(product)
            .bind(now_ms as i64)
            .fetch_optional(self.pool())
            .await
            .map_err(map_err)?;
            Ok(row.as_ref().map(from_row))
        }

        async fn upsert(&self, mut content: Content, _actor: &str) -> CmsResult<Content> {
            content.kind = validate_kind(&content.kind)?;
            content.slug = validate_slug(&content.slug)?;
            content.status = validate_status(&content.status)?;
            content.title = content.title.trim().to_string();
            if content.title.is_empty() {
                return Err(CmsError::Invalid("title required".into()));
            }
            if content.ends_at_unix_ms != 0 && content.ends_at_unix_ms <= content.starts_at_unix_ms
            {
                return Err(CmsError::Invalid("invalid content window".into()));
            }
            let product_id = content
                .tenant_product_id
                .clone()
                .or_else(active_product_id)
                .ok_or_else(|| CmsError::Invalid("tenant_product_required".into()))?;
            content.tenant_product_id = Some(product_id);
            let now = now_ms();
            if content.id.is_empty() {
                content.id = format!("cms_{}", Uuid::new_v4().simple());
            }
            let existing =
                sqlx::query("SELECT version, created_at_unix_ms FROM cms_content WHERE id=$1")
                    .bind(&content.id)
                    .fetch_optional(self.pool())
                    .await
                    .map_err(map_err)?;
            let (version, created) = existing
                .as_ref()
                .map(|row| {
                    (
                        row.get::<i64, _>("version") + 1,
                        row.get::<i64, _>("created_at_unix_ms"),
                    )
                })
                .unwrap_or((1, now as i64));
            sqlx::query(
                "INSERT INTO cms_content
                 (id,kind,slug,title,body,image_url,link_url,sort,status,
                  starts_at_unix_ms,ends_at_unix_ms,tenant_id,tenant_product_id,version,created_at_unix_ms,updated_at_unix_ms)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16)
                 ON CONFLICT (id) DO UPDATE SET
                   kind=EXCLUDED.kind, slug=EXCLUDED.slug, title=EXCLUDED.title,
                   body=EXCLUDED.body, image_url=EXCLUDED.image_url, link_url=EXCLUDED.link_url,
                   sort=EXCLUDED.sort, status=EXCLUDED.status,
                   starts_at_unix_ms=EXCLUDED.starts_at_unix_ms,
                   ends_at_unix_ms=EXCLUDED.ends_at_unix_ms,
                   tenant_id=EXCLUDED.tenant_id,
                   tenant_product_id=EXCLUDED.tenant_product_id, version=EXCLUDED.version,
                   updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
            )
            .bind(&content.id)
            .bind(&content.kind)
            .bind(&content.slug)
            .bind(&content.title)
            .bind(&content.body)
            .bind(&content.image_url)
            .bind(&content.link_url)
            .bind(content.sort)
            .bind(&content.status)
            .bind(content.starts_at_unix_ms as i64)
            .bind(content.ends_at_unix_ms as i64)
            .bind(&content.tenant_id)
            .bind(&content.tenant_product_id)
            .bind(version)
            .bind(created)
            .bind(now as i64)
            .execute(self.pool())
            .await
            .map_err(|error| match error {
                sqlx::Error::Database(db) if db.message().contains("unique") => {
                    CmsError::Conflict("content slug already exists".into())
                }
                other => map_err(other),
            })?;
            let row = sqlx::query("SELECT * FROM cms_content WHERE id=$1")
                .bind(&content.id)
                .fetch_one(self.pool())
                .await
                .map_err(map_err)?;
            Ok(from_row(&row))
        }

        async fn set_status(&self, id: &str, status: &str, _actor: &str) -> CmsResult<Content> {
            let status = validate_status(status)?;
            let row = sqlx::query(
                "UPDATE cms_content
                 SET status=$2, version=version+1, updated_at_unix_ms=$3
                 WHERE id=$1 RETURNING *",
            )
            .bind(id)
            .bind(status)
            .bind(now_ms() as i64)
            .fetch_optional(self.pool())
            .await
            .map_err(map_err)?
            .ok_or(CmsError::NotFound)?;
            Ok(from_row(&row))
        }

        async fn delete(&self, id: &str) -> CmsResult<()> {
            sqlx::query("DELETE FROM cms_content WHERE id=$1")
                .bind(id)
                .execute(self.pool())
                .await
                .map_err(map_err)?;
            Ok(())
        }
    }
}

#[cfg(feature = "postgres")]
pub use pg::PgContentStore;

#[cfg(test)]
mod tests {
    use super::*;
    use forge_kernel::core::{
        with_tenant, with_tenant_product, TenantContext, TenantId, TenantProductScope,
    };

    fn content(kind: &str, slug: &str) -> Content {
        Content {
            id: String::new(),
            kind: kind.into(),
            slug: slug.into(),
            title: "Title".into(),
            body: None,
            image_url: None,
            link_url: None,
            sort: 0,
            status: "published".into(),
            starts_at_unix_ms: 0,
            ends_at_unix_ms: 0,
            tenant_id: Some("t1".into()),
            tenant_product_id: None,
            version: 0,
            created_at_unix_ms: 0,
            updated_at_unix_ms: 0,
        }
    }

    async fn in_scope<F: std::future::Future>(product: &str, fut: F) -> F::Output {
        let tenant = TenantId::new("t1").expect("tenant");
        let scope = TenantProductScope {
            tenant_id: tenant.clone(),
            tenant_product_id: product.to_string(),
        };
        with_tenant_product(scope, with_tenant(TenantContext::Tenant(tenant), fut)).await
    }

    #[tokio::test]
    async fn content_is_product_scoped_and_published_by_window() {
        let store = MemoryContentStore::new();
        let row = in_scope("t1:mall", async {
            let row = store
                .upsert(content("page", "about"), "test")
                .await
                .unwrap();
            assert_eq!(
                store
                    .get_published(Some("t1"), "page", "about", now_ms())
                    .await
                    .unwrap()
                    .unwrap()
                    .id,
                row.id
            );
            assert!(store
                .get_published(Some("t2"), "page", "about", now_ms())
                .await
                .unwrap()
                .is_none());
            assert!(store
                .get_published(None, "page", "about", now_ms())
                .await
                .unwrap()
                .is_none());
            row
        })
        .await;
        in_scope("t1:mall", async {
            store.set_status(&row.id, "draft", "test").await.unwrap();
            assert!(store
                .get_published(Some("t1"), "page", "about", now_ms())
                .await
                .unwrap()
                .is_none());
        })
        .await;
    }

    #[tokio::test]
    async fn content_is_isolated_per_tenant_product_instance() {
        let store = MemoryContentStore::new();
        let first = in_scope("t1:mall", async {
            let mut row = content("page", "about");
            row.title = "Mall".into();
            store.upsert(row, "test").await.unwrap()
        })
        .await;
        let second = in_scope("t1:cms", async {
            let mut row = content("page", "about");
            row.title = "Cms".into();
            store.upsert(row, "test").await.unwrap()
        })
        .await;
        assert_ne!(first.id, second.id);
        in_scope("t1:mall", async {
            let found = store
                .get_published(Some("t1"), "page", "about", now_ms())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(found.id, first.id);
        })
        .await;
        in_scope("t1:cms", async {
            let found = store
                .get_published(Some("t1"), "page", "about", now_ms())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(found.id, second.id);
        })
        .await;
    }

    #[tokio::test]
    async fn upsert_requires_product_context() {
        let store = MemoryContentStore::new();
        let err = store
            .upsert(content("page", "about"), "test")
            .await
            .unwrap_err();
        assert!(matches!(err, CmsError::Invalid(_)));
    }

    #[tokio::test]
    async fn slug_is_unique_per_tenant_product_and_kind() {
        let store = MemoryContentStore::new();
        in_scope("t1:mall", async {
            store
                .upsert(content("banner", "home"), "test")
                .await
                .unwrap();
        })
        .await;
        in_scope("t1:mall", async {
            let err = store
                .upsert(content("banner", "home"), "test")
                .await
                .unwrap_err();
            assert!(matches!(err, CmsError::Conflict(_)));
            store.upsert(content("page", "home"), "test").await.unwrap();
        })
        .await;
        in_scope("t1:cms", async {
            store
                .upsert(content("banner", "home"), "test")
                .await
                .unwrap();
        })
        .await;
    }
}
