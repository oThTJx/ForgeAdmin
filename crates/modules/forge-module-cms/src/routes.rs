//! CMS HTTP: Admin content management + public/member reads.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::{require_permission as require_perm, CurrentUser, MemberPrincipal};
use forge_kernel::core::{
    attrs_tenant, attrs_tenant_context, permissions_grant, validate_tenant_id,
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
    Off,
    All,
    Tenant(String),
}

fn cms_access(user: &CurrentUser, tenant_scoped: bool) -> Result<CmsAccess, WebError> {
    if !tenant_scoped {
        return Ok(CmsAccess::Off);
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
        CmsAccess::Off | CmsAccess::All => true,
        CmsAccess::Tenant(current) => tenant == Some(current.as_str()) || tenant.is_none(),
    }
}

fn writable(access: &CmsAccess, tenant: Option<&str>) -> bool {
    !matches!(access, CmsAccess::Tenant(_)) || tenant.is_some()
}

fn write_tenant(user: &CurrentUser, tenant_scoped: bool) -> Result<Option<String>, WebError> {
    if !tenant_scoped {
        return Ok(None);
    }
    if permissions_grant(user.user.permissions.iter().map(String::as_str), "*") {
        return Ok(attrs_tenant_context(&user.user.attrs).map(str::to_string));
    }
    let raw = attrs_tenant(&user.user.attrs)
        .ok_or_else(|| WebError::Forbidden("tenant_required".into()))?;
    validate_tenant_id(raw)
        .map(Some)
        .map_err(|_| WebError::Forbidden("tenant_invalid".into()))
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
        include_global: state.tenant_scoped,
        global_only: false,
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
    let (page, size) = page_from_query(&params);
    let filter = ContentFilter {
        kind: Some(kind),
        status: None,
        query: None,
        tenant_id: None,
        include_global: true,
        global_only: true,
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
    let content = state
        .store
        .get_published(None, &kind, &slug, now_ms())
        .await
        .map_err(map)?
        .filter(|content| content.tenant_id.is_none())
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
    let (page, size) = page_from_query(&params);
    let filter = ContentFilter {
        kind: Some(kind),
        status: None,
        query: None,
        tenant_id: Some(principal.tenant_id.clone()),
        include_global: true,
        global_only: false,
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
