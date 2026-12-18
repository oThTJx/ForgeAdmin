//! CMS HTTP: Admin content management + public/member reads.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::{require_permission as require_perm, CurrentUser, MemberPrincipal};
use forge_kernel::core::{
    attrs_tenant, attrs_tenant_context, current_tenant_product, permissions_grant,
    require_tenant_product_id, validate_tenant_id, SINGLE_TENANT_ID,
};
use forge_web_axum::{
    MemberRouterContribution, PublicRouterContribution, RouteCatalog, RouterContribution, WebError,
};
use http::Method;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::content::*;

#[derive(Clone)]
pub struct CmsHttpState {
    pub store: Arc<dyn ContentStore>,
    pub audit: SharedAudit,
    pub tenant_scoped: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CmsAccess {
    All,
    Tenant(String),
}

fn cms_access(user: &CurrentUser, tenant_scoped: bool) -> Result<CmsAccess, WebError> {
    if !tenant_scoped {
        return Ok(CmsAccess::Tenant(SINGLE_TENANT_ID.to_string()));
    }
    if permissions_grant(user.user.permissions.iter().map(String::as_str), "*") {
        return Ok(match attrs_tenant_context(&user.user.attrs) {
            Some(tenant) => CmsAccess::Tenant(tenant.to_string()),
            None => CmsAccess::All,
        });
    }
    let raw = attrs_tenant(&user.user.attrs)
        .ok_or_else(|| WebError::Forbidden("tenant_required".into()))?;
    validate_tenant_id(raw)
        .map(CmsAccess::Tenant)
        .map_err(|_| WebError::Forbidden("tenant_invalid".into()))
}

fn tenant_filter(access: &CmsAccess) -> Option<String> {
    match access {
        CmsAccess::Tenant(tenant) => Some(tenant.clone()),
        _ => None,
    }
}

fn visible(access: &CmsAccess, tenant: Option<&str>) -> bool {
    match access {
        CmsAccess::All => true,
        CmsAccess::Tenant(current) => tenant == Some(current.as_str()),
    }
}

fn writable(access: &CmsAccess, tenant: Option<&str>) -> bool {
    match access {
        CmsAccess::All => true,
        CmsAccess::Tenant(current) => tenant == Some(current.as_str()),
    }
}

fn write_tenant(user: &CurrentUser, tenant_scoped: bool) -> Result<Option<String>, WebError> {
    if !tenant_scoped {
        return Ok(Some(SINGLE_TENANT_ID.to_string()));
    }
    if permissions_grant(user.user.permissions.iter().map(String::as_str), "*") {
        return Ok(attrs_tenant_context(&user.user.attrs)
            .map(str::to_string)
            .or_else(|| {
                current_tenant_product().map(|scope| scope.tenant_id.as_str().to_string())
            }));
    }
    let raw = attrs_tenant(&user.user.attrs)
        .ok_or_else(|| WebError::Forbidden("tenant_required".into()))?;
    validate_tenant_id(raw)
        .map(Some)
        .map_err(|_| WebError::Forbidden("tenant_invalid".into()))
}

fn require_product_scope() -> Result<String, WebError> {
    require_tenant_product_id().map_err(|_| WebError::Forbidden("tenant_product_required".into()))
}

fn current_tenant_id() -> Result<String, WebError> {
    current_tenant_product()
        .map(|scope| scope.tenant_id.as_str().to_string())
        .ok_or_else(|| WebError::Forbidden("tenant_product_required".into()))
}

fn map(error: CmsError) -> WebError {
    match error {
        CmsError::NotFound => WebError::NotFound,
        CmsError::Conflict(message) => WebError::Conflict(message),
        CmsError::Invalid(message) => WebError::BadRequest(message),
        CmsError::Storage(message) => {
            tracing::error!(error = %message, "cms storage failure");
            WebError::Internal("cms storage error".into())
        }
    }
}

fn page_from_query(params: &std::collections::BTreeMap<String, String>) -> (u64, u64) {
    let page = params
        .get("pagination[page]")
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(1)
        .max(1);
    let size = params
        .get("pagination[pageSize]")
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(50)
        .clamp(1, 200);
    (page, size)
}

fn page_json<T: serde::Serialize>(items: Vec<T>, total: u64, page: u64, size: u64) -> Value {
    json!({ "data": items, "total": total, "page": page, "pageSize": size })
}

async fn list_content(
    user: CurrentUser,
    State(state): State<CmsHttpState>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "cms.access")?;
    let access = cms_access(&user, state.tenant_scoped)?;
    let (page, size) = page_from_query(&params);
    let filter = ContentFilter {
        kind: params.get("kind").cloned(),
        status: params.get("status").cloned(),
        query: params.get("q").cloned(),
        tenant_id: tenant_filter(&access),
        published_only: false,
        limit: Some(size as i64),
        offset: Some((page - 1) as i64 * size as i64),
    };
    let total = state.store.count(&filter).await.map_err(map)?;
    let rows = state.store.list(filter).await.map_err(map)?;
    Ok(Json(page_json(rows, total, page, size)))
}

#[derive(Debug, Deserialize)]
struct ContentBody {
    #[serde(default)]
    id: Option<String>,
    kind: String,
    slug: String,
    title: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    image_url: Option<String>,
    #[serde(default)]
    link_url: Option<String>,
    #[serde(default)]
    sort: i32,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    starts_at_unix_ms: u64,
    #[serde(default)]
    ends_at_unix_ms: u64,
}

async fn upsert_content(
    user: CurrentUser,
    State(state): State<CmsHttpState>,
    Json(body): Json<ContentBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "cms.manage")?;
    let access = cms_access(&user, state.tenant_scoped)?;
    let id = body.id.unwrap_or_default();
    let mut existing_tenant = None;
    let mut existing_status = None;
    if !id.is_empty() {
        let existing = state
            .store
            .get(&id)
            .await
            .map_err(map)?
            .ok_or(WebError::NotFound)?;
        if !visible(&access, existing.tenant_id.as_deref()) {
            return Err(WebError::NotFound);
        }
        if !writable(&access, existing.tenant_id.as_deref()) {
            return Err(WebError::Forbidden(
                "global content is platform-managed".into(),
            ));
        }
        existing_tenant = existing.tenant_id;
        existing_status = Some(existing.status);
    }
    let mut tenant_id = write_tenant(&user, state.tenant_scoped)?;
    if tenant_id.is_none() && state.tenant_scoped {
        tenant_id = existing_tenant;
    }
    let saved = state
        .store
        .upsert(
            Content {
                id,
                kind: body.kind,
                slug: body.slug,
                title: body.title,
                body: body.body,
                image_url: body.image_url,
                link_url: body.link_url,
                sort: body.sort,
                status: body
                    .status
                    .or(existing_status)
                    .unwrap_or_else(|| "draft".into()),
                starts_at_unix_ms: body.starts_at_unix_ms,
                ends_at_unix_ms: body.ends_at_unix_ms,
                tenant_id,
                tenant_product_id: None,
                version: 0,
                created_at_unix_ms: 0,
                updated_at_unix_ms: 0,
            },
            &user.user.id,
        )
        .await
        .map_err(map)?;
    append_audit(
        &*state.audit,
        Some(&user.user.id),
        "cms",
        Some(&saved.id),
        "content.write",
        None,
        Some(json!({ "kind": saved.kind, "slug": saved.slug, "status": saved.status })),
    )
    .await?;
    Ok(Json(json!({ "data": saved })))
}

#[derive(Debug, Deserialize)]
struct StatusBody {
    status: String,
}

async fn set_status(
    user: CurrentUser,
    State(state): State<CmsHttpState>,
    Path(id): Path<String>,
    Json(body): Json<StatusBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "cms.manage")?;
    let access = cms_access(&user, state.tenant_scoped)?;
    let existing = state
        .store
        .get(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !visible(&access, existing.tenant_id.as_deref())
        || !writable(&access, existing.tenant_id.as_deref())
    {
        return Err(WebError::NotFound);
    }
    let saved = state
        .store
        .set_status(&id, &body.status, &user.user.id)
        .await
        .map_err(map)?;
    append_audit(
        &*state.audit,
        Some(&user.user.id),
        "cms",
        Some(&id),
        "content.status",
        Some(json!({ "status": existing.status })),
        Some(json!({ "status": saved.status })),
    )
    .await?;
    Ok(Json(json!({ "data": saved })))
}

async fn delete_content(
    user: CurrentUser,
    State(state): State<CmsHttpState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "cms.manage")?;
    let access = cms_access(&user, state.tenant_scoped)?;
    let existing = state
        .store
        .get(&id)
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    if !visible(&access, existing.tenant_id.as_deref())
        || !writable(&access, existing.tenant_id.as_deref())
    {
        return Err(WebError::NotFound);
    }
    state.store.delete(&id).await.map_err(map)?;
    append_audit(
        &*state.audit,
        Some(&user.user.id),
        "cms",
        Some(&id),
        "content.delete",
        None,
        Some(json!({ "kind": existing.kind, "slug": existing.slug })),
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

pub fn protected_routes(state: CmsHttpState) -> RouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/admin/cms/content")
        .route(Method::POST, "/admin/cms/content")
        .route(Method::POST, "/admin/cms/content/{id}/status")
        .route(Method::DELETE, "/admin/cms/content/{id}");
    let router = Router::new()
        .route("/admin/cms/content", get(list_content).post(upsert_content))
        .route("/admin/cms/content/{id}/status", post(set_status))
        .route("/admin/cms/content/{id}", delete(delete_content))
        .with_state(state);
    RouterContribution::new(router, catalog)
}

// ---------------- Public / member reads ----------------

async fn public_list(
    State(state): State<CmsHttpState>,
    Path(kind): Path<String>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_product_scope()?;
    let tenant_id = current_tenant_id()?;
    let (page, size) = page_from_query(&params);
    let filter = ContentFilter {
        kind: Some(kind),
        status: None,
        query: None,
        tenant_id: Some(tenant_id),
        published_only: true,
        limit: Some(size as i64),
        offset: Some((page - 1) as i64 * size as i64),
    };
    let total = state.store.count(&filter).await.map_err(map)?;
    let data: Vec<Content> = state.store.list(filter).await.map_err(map)?;
    Ok(Json(page_json(data, total, page, size)))
}

async fn public_get(
    State(state): State<CmsHttpState>,
    Path((kind, slug)): Path<(String, String)>,
) -> Result<Json<Value>, WebError> {
    require_product_scope()?;
    let tenant_id = current_tenant_id()?;
    let content = state
        .store
        .get_published(Some(&tenant_id), &kind, &slug, now_ms())
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    Ok(Json(json!({ "data": content })))
}

pub fn public_routes(state: CmsHttpState) -> PublicRouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/content/{kind}")
        .route(Method::GET, "/content/{kind}/{slug}");
    let router = Router::new()
        .route("/content/{kind}", get(public_list))
        .route("/content/{kind}/{slug}", get(public_get))
        .with_state(state);
    PublicRouterContribution::new(router, catalog)
}

async fn member_list(
    principal: MemberPrincipal,
    State(state): State<CmsHttpState>,
    Path(kind): Path<String>,
    Query(params): Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    let scope = current_tenant_product()
        .ok_or_else(|| WebError::Forbidden("tenant_product_required".into()))?;
    if scope.tenant_id.as_str() != principal.tenant_id {
        return Err(WebError::Forbidden("tenant_product_forbidden".into()));
    }
    let (page, size) = page_from_query(&params);
    let filter = ContentFilter {
        kind: Some(kind),
        status: None,
        query: None,
        tenant_id: Some(principal.tenant_id.clone()),
        published_only: true,
        limit: Some(size as i64),
        offset: Some((page - 1) as i64 * size as i64),
    };
    let total = state.store.count(&filter).await.map_err(map)?;
    let data = state.store.list(filter).await.map_err(map)?;
    Ok(Json(page_json(data, total, page, size)))
}

async fn member_get(
    principal: MemberPrincipal,
    State(state): State<CmsHttpState>,
    Path((kind, slug)): Path<(String, String)>,
) -> Result<Json<Value>, WebError> {
    let scope = current_tenant_product()
        .ok_or_else(|| WebError::Forbidden("tenant_product_required".into()))?;
    if scope.tenant_id.as_str() != principal.tenant_id {
        return Err(WebError::Forbidden("tenant_product_forbidden".into()));
    }
    let content = state
        .store
        .get_published(Some(&principal.tenant_id), &kind, &slug, now_ms())
        .await
        .map_err(map)?
        .ok_or(WebError::NotFound)?;
    Ok(Json(json!({ "data": content })))
}

pub fn member_routes(state: CmsHttpState) -> MemberRouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/member/content/{kind}")
        .route(Method::GET, "/member/content/{kind}/{slug}");
    let router = Router::new()
        .route("/member/content/{kind}", get(member_list))
        .route("/member/content/{kind}/{slug}", get(member_get))
        .with_state(state);
    MemberRouterContribution::new(router, catalog)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::{Content, MemoryContentStore};
    use forge_admin_runtime::MemoryAuditLog;
    use forge_kernel::core::{with_tenant, with_tenant_product, TenantContext, TenantId, TenantProductScope};
    use std::collections::BTreeMap;
    use std::sync::Arc;

    async fn in_scope<F: std::future::Future>(tenant: &str, product: &str, fut: F) -> F::Output {
        let tenant_id = TenantId::new(tenant).unwrap();
        let scope = TenantProductScope {
            tenant_id: tenant_id.clone(),
            tenant_product_id: product.to_string(),
        };
        with_tenant_product(scope, with_tenant(TenantContext::Tenant(tenant_id), fut)).await
    }

    fn state() -> CmsHttpState {
        CmsHttpState {
            store: Arc::new(MemoryContentStore::new()),
            audit: MemoryAuditLog::shared(),
            tenant_scoped: true,
        }
    }

    fn content(title: &str) -> Content {
        Content {
            id: String::new(),
            kind: "page".into(),
            slug: "about".into(),
            title: title.into(),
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

    #[tokio::test]
    async fn public_and_member_reads_require_product_context_and_isolate_instances() {
        let state = state();
        for (product, title) in [("t1:mall", "Mall"), ("t1:cms", "Cms")] {
            in_scope("t1", product, async {
                state
                    .store
                    .upsert(content(title), "test")
                    .await
                    .unwrap();
            })
            .await;
        }

        let missing = public_list(
            State(state.clone()),
            Path("page".into()),
            Query(BTreeMap::new()),
        )
        .await;
        assert!(missing.is_err(), "public read without product must fail closed");

        let (status, body) = in_scope("t1", "t1:mall", async {
            let listed = public_list(
                State(state.clone()),
                Path("page".into()),
                Query(BTreeMap::new()),
            )
            .await
            .unwrap();
            let body = listed.0;
            let fetched = public_get(
                State(state.clone()),
                Path(("page".into(), "about".into())),
            )
            .await
            .unwrap();
            (body, fetched.0)
        })
        .await;
        assert_eq!(status["data"][0]["title"], "Mall");
        assert_eq!(body["data"]["title"], "Mall");

        let principal = MemberPrincipal {
            member_id: "m1".into(),
            tenant_id: "t1".into(),
            test_only: false,
        };
        let wrong_tenant = in_scope("t2", "t2:mall", async {
            member_list(
                principal.clone(),
                State(state.clone()),
                Path("page".into()),
                Query(BTreeMap::new()),
            )
            .await
        })
        .await;
        assert!(wrong_tenant.is_err(), "member tenant must match product tenant");

        let member_body = in_scope("t1", "t1:cms", async {
            let listed = member_list(
                principal.clone(),
                State(state.clone()),
                Path("page".into()),
                Query(BTreeMap::new()),
            )
            .await
            .unwrap();
            assert_eq!(listed.0["data"][0]["title"], "Cms");
            let fetched = member_get(
                principal,
                State(state),
                Path(("page".into(), "about".into())),
            )
            .await
            .unwrap();
            fetched.0
        })
        .await;
        assert_eq!(member_body["data"]["title"], "Cms");
    }
}
