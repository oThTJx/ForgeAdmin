//! Application access (ADR-030 §4): login binding, application list, grants.
//!
//! Grants resolve against the **session tenant binding** (ADR-031), never a
//! request header: deployment rows ∪ tenant rows of the effective tenant, plus
//! every catalog application for `is_super_admin`. The app is an outer gate;
//! permission codes stay global.

use super::{require_perm, SharedCatalog, SharedInvalidation, SharedSessions, SharedUsers};
use crate::app_catalog::{AppAccessPolicy, AppCatalog, AppEntry, SharedAppCatalog};
use crate::catalog::{effective_app_keys, AppGrantRecord, AppGrantScope};
use crate::tenant::{
    access_filter, actor_access, is_super_admin, SharedTenantScope,
    TenantAccess,
};
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use axum::Json;
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::{
    new_session_id, set_session_cookie, unix_now, CurrentUser, SessionRecord, TenantBinding,
    UserAccount,
};
use forge_web_axum::WebError;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;

/// Machine code: the session holds no application binding yet.
pub const APP_SELECTION_REQUIRED: &str = "app_selection_required";
/// Machine code: the bound application is not the one this route belongs to.
pub const APP_SCOPE_DENIED: &str = "app_scope_denied";
/// Machine code: no grant at all — login fails closed.
pub const NO_APP_GRANTED: &str = "no_app_granted";
/// Machine code: no product candidate — the account may not enter any product.
pub const NO_PRODUCT_GRANTED: &str = "no_product_granted";

/// Granted application keys of `user` for `tenant`, intersected with the
/// tenant's product entitlement and restricted to the boot catalog.
pub(super) async fn granted_app_keys(
    catalog: &dyn crate::catalog::CatalogStore,
    apps: &AppCatalog,
    products: &crate::product_catalog::ProductCatalog,
    scope: &crate::tenant::TenantScope,
    user: &UserAccount,
    tenant: Option<&str>,
) -> Result<BTreeSet<String>, WebError> {
    if is_super_admin(user) {
        return Ok(apps.keys().map(str::to_string).collect());
    }
    let keys = effective_app_keys(catalog, &user.id, tenant)
        .await
        .map_err(WebError::Internal)?;
    let product_ids = match tenant {
        Some(tenant) => catalog
            .list_tenant_products(tenant.to_string())
            .await
            .map_err(WebError::Internal)?,
        None => Vec::new(),
    };
    let entitled = crate::entitlement::entitled_app_keys(products, scope, &product_ids, apps);
    Ok(keys
        .into_iter()
        .filter(|key| apps.contains(key) && entitled.contains(key))
        .collect())
}

/// Outcome of the login-time application resolution (ADR-030 §6.2).
#[derive(Debug)]
pub(super) struct AppBinding {
    /// Application bound to the session, if one was chosen without a picker.
    pub app_key: Option<String>,
    /// Granted applications (catalog order) for the picker / switcher.
    pub applications: Vec<Value>,
    /// True when the client must ask the user to pick an application.
    pub selection_required: bool,
}

fn summaries(entries: &[&AppEntry]) -> Vec<Value> {
    entries.iter().map(|entry| entry.summary()).collect()
}

/// Resolve the session's application at login.
///
/// - `Global` session: platform console only, no business application.
/// - zero grants: reject (`no_app_granted`).
/// - `ui.multi_app.enabled == false`: bind the single business grant; platform
///   only when no business grant exists; more than one business grant is a
///   configuration error.
/// - `ui.multi_app.enabled == true`: one grant binds directly, several go to the
///   picker.
pub(super) async fn resolve_login_app_binding(
    catalog: &dyn crate::catalog::CatalogStore,
    apps: &AppCatalog,
    products: &crate::product_catalog::ProductCatalog,
    policy: &dyn AppAccessPolicy,
    scope: &crate::tenant::TenantScope,
    user: &UserAccount,
    binding: &TenantBinding,
) -> Result<AppBinding, WebError> {
    let tenant = match binding {
        TenantBinding::Global => {
            return Ok(AppBinding {
                app_key: None,
                applications: Vec::new(),
                selection_required: false,
            })
        }
        TenantBinding::Tenant { tenant_id } => tenant_id.as_str(),
    };
    // Login runs on the unauthenticated public route, before request middleware
    // has a tenant context. Grant and settings reads are tenant-owned, so scope
    // them to the session's chosen tenant while resolving the app binding.
    let tenant_context = forge_kernel::core::TenantId::new(tenant.to_string())
        .map(forge_kernel::core::TenantContext::Tenant)
        .map_err(|error| WebError::BadRequest(format!("invalid tenant: {error}")))?;
    let granted = forge_kernel::core::with_tenant(
        tenant_context.clone(),
        granted_app_keys(catalog, apps, products, scope, user, Some(tenant)),
    )
    .await?;
    if granted.is_empty() {
        return Err(WebError::Forbidden(NO_APP_GRANTED.into()));
    }
    let entries = apps.granted_entries(&granted);
    // Platform operators are an ops console, not another multi-app end user:
    // always bind the platform application and skip the picker.
    if is_super_admin(user) {
        let platform_key = crate::app_catalog::PLATFORM_APP_KEY;
        if !apps.contains(platform_key) {
            return Err(WebError::Internal(
                "platform application missing from catalog".into(),
            ));
        }
        return Ok(AppBinding {
            app_key: Some(platform_key.to_string()),
            applications: summaries(&entries),
            selection_required: false,
        });
    }
    let multi_app =
        forge_kernel::core::with_tenant(tenant_context, policy.multi_app_enabled(Some(tenant)))
            .await
            .map_err(WebError::Internal)?;

    let business: Vec<&AppEntry> = entries
        .iter()
        .copied()
        .filter(|entry| !entry.platform)
        .collect();
    let app_key = if multi_app {
        match entries.len() {
            1 => Some(entries[0].app_key.clone()),
            _ => None,
        }
    } else {
        match business.len() {
            1 => Some(business[0].app_key.clone()),
            0 => entries
                .iter()
                .find(|entry| entry.platform)
                .map(|entry| entry.app_key.clone()),
            _ => {
                return Err(WebError::Forbidden(
                    "multi_app_disabled_multiple_grants".into(),
                ))
            }
        }
    };
    let selection_required = app_key.is_none();
    Ok(AppBinding {
        app_key,
        applications: summaries(&entries),
        selection_required,
    })
}

/// Effective tenant for grant resolution (`None` = Global / no tenant scope).
pub(super) fn effective_grant_tenant(access: Option<&TenantAccess>) -> Option<String> {
    access_filter(access).map(str::to_string)
}

/// Bind the session application after an MFA challenge completes the login.
///
/// Same rules as [`resolve_login_app_binding`]; only the bound key is returned
/// because the factor response has no picker surface yet (an unbound result
/// simply leaves the session to the app picker).
pub(super) async fn bind_app_after_mfa(
    catalog: &dyn crate::catalog::CatalogStore,
    apps: &AppCatalog,
    products: &crate::product_catalog::ProductCatalog,
    policy: &dyn AppAccessPolicy,
    scope: &crate::tenant::TenantScope,
    user: &UserAccount,
    binding: &TenantBinding,
) -> Result<Option<String>, WebError> {
    let outcome =
        resolve_login_app_binding(catalog, apps, products, policy, scope, user, binding).await?;
    Ok(outcome.app_key)
}

fn app_summary(apps: &AppCatalog, keys: &BTreeSet<String>) -> Vec<Value> {
    summaries(&apps.granted_entries(keys))
}

#[derive(Deserialize)]
pub(super) struct BindAppIn {
    app_key: String,
}

fn json_response_with_cookie(
    value: &Value,
    cookie: http::HeaderValue,
) -> Result<Response, WebError> {
    let mut headers = http::HeaderMap::new();
    headers.insert(http::header::SET_COOKIE, cookie);
    Ok((http::StatusCode::OK, headers, axum::Json(value.clone())).into_response())
}

/// `GET /admin/apps` — granted applications for the effective tenant.
pub(super) async fn list_my_apps(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(apps): State<SharedAppCatalog>,
    State(products): State<crate::SharedProductRegistry>,
    State(scope): State<SharedTenantScope>,
) -> Result<Json<Value>, WebError> {
    let access = actor_access(&user, &scope)?;
    let tenant = effective_grant_tenant(access.as_ref());
    products.ensure_fresh(std::time::Duration::from_secs(5)).await.map_err(WebError::Internal)?;
    let product_catalog = products.snapshot();
    let granted = granted_app_keys(
        catalog.as_ref(),
        apps.as_ref(),
        product_catalog.as_ref(),
        scope.as_ref(),
        &user.user,
        tenant.as_deref(),
    )
    .await?;
    Ok(Json(json!({
        "data": app_summary(apps.as_ref(), &granted),
        "app_key": user.app_key,
        "app_selection_required": user.app_key.is_none(),
        "tenant_id": tenant,
    })))
}

/// `POST /admin/session/app` — bind (and rotate) the session's application.
///
/// Same cookie authentication as every admin write, plus the same-origin check;
/// the session id is rotated so a cross-site bind or session fixation attempt
/// cannot succeed. A `Global` session never binds a business application.
pub(super) async fn bind_session_app(
    user: CurrentUser,
    headers: http::HeaderMap,
    State(catalog): State<SharedCatalog>,
    State(apps): State<SharedAppCatalog>,
    State(products): State<crate::SharedProductRegistry>,
    State(scope): State<SharedTenantScope>,
    State(sessions): State<SharedSessions>,
    State(cookie): State<super::SecureSessionCookie>,
    Json(input): Json<BindAppIn>,
) -> Result<Response, WebError> {
    super::auth::require_same_origin(&headers)?;
    let app_key = input.app_key.trim().to_string();
    if !apps.contains(&app_key) {
        return Err(WebError::BadRequest("invalid_app".into()));
    }
    let tenant = match &user.tenant {
        TenantBinding::Tenant { tenant_id } => tenant_id.clone(),
        TenantBinding::Global => {
            return Err(WebError::Forbidden("global_app_binding_forbidden".into()))
        }
    };
    products.ensure_fresh(std::time::Duration::from_secs(5)).await.map_err(WebError::Internal)?;
    let product_catalog = products.snapshot();
    let granted = granted_app_keys(
        catalog.as_ref(),
        apps.as_ref(),
        product_catalog.as_ref(),
        scope.as_ref(),
        &user.user,
        Some(tenant.as_str()),
    )
    .await?;
    if !granted.contains(&app_key) {
        return Err(WebError::Forbidden("app_not_granted".into()));
    }

    let current = sessions
        .get(&user.session_id)
        .await
        .map_err(WebError::from)?
        .ok_or_else(|| WebError::Unauthorized("session missing".into()))?;
    let now = unix_now();
    let new_id = new_session_id();
    let rotated = SessionRecord {
        session_id: new_id.clone(),
        user_id: current.user_id,
        permissions: user.user.permissions.clone(),
        perm_version: user.user.perm_version,
        entry_id: current.entry_id,
        created_at_unix: now,
        expires_at_unix: current.expires_at_unix,
        tenant: current.tenant.clone(),
        app_key: Some(app_key.clone()),
    product_id: None,
    };
    sessions.create(rotated).await.map_err(WebError::from)?;
    sessions
        .delete(&user.session_id)
        .await
        .map_err(WebError::from)?;

    let max_age = current
        .expires_at_unix
        .map(|exp| exp.saturating_sub(now))
        .unwrap_or(60 * 60 * 12);
    let home_path = apps.get(&app_key).map(|entry| entry.home_path.clone());
    json_response_with_cookie(
        &json!({
            "ok": true,
            "app_key": app_key,
            "home_path": home_path,
            "expires_at": current.expires_at_unix,
        }),
        set_session_cookie(&new_id, max_age, cookie.0),
    )
}

#[derive(Deserialize)]
pub(super) struct GrantAppIn {
    app_key: String,
    /// `deployment` (platform operators only) or `tenant` (default).
    #[serde(default)]
    scope: Option<String>,
    /// Target tenant for a `tenant` grant (platform operators only).
    #[serde(default)]
    tenant_id: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct GrantQuery {
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    tenant_id: Option<String>,
}

/// Resolve the `(scope, tenant)` a grant write targets.
///
/// Platform operators may target `deployment` or any tenant; tenant
/// administrators own their own tenant only.
fn resolve_grant_target(
    user: &CurrentUser,
    scope: &crate::tenant::TenantScope,
    requested_scope: Option<&str>,
    requested_tenant: Option<&str>,
) -> Result<(AppGrantScope, Option<String>), WebError> {
    let platform = crate::tenant::is_platform_domain_actor(user);
    let requested_scope = requested_scope.map(str::trim).filter(|s| !s.is_empty());
    if requested_scope == Some("deployment") {
        if !platform {
            return Err(WebError::Forbidden("platform_domain_required".into()));
        }
        return Ok((AppGrantScope::Deployment, None));
    }
    if let Some(other) = requested_scope {
        if other != "tenant" {
            return Err(WebError::BadRequest("invalid_grant_scope".into()));
        }
    }
    let access = actor_access(user, scope)?;
    let accessible = access_filter(access.as_ref()).map(str::to_string);
    let tenant = match requested_tenant.map(str::trim).filter(|s| !s.is_empty()) {
        Some(tenant) => tenant.to_string(),
        None => match accessible.as_deref() {
            Some(tenant) => tenant.to_string(),
            None => return Err(WebError::BadRequest("tenant_id required".into())),
        },
    };
    if !platform {
        if accessible.as_deref() != Some(tenant.as_str()) {
            return Err(WebError::Forbidden("tenant_forbidden".into()));
        }
    }
    Ok((AppGrantScope::Tenant, Some(tenant)))
}

async fn require_known_user(
    users: &dyn forge_auth::UserDirectory,
    id: &str,
) -> Result<(), WebError> {
    let account = users.find_by_id(id).await.map_err(WebError::from)?;
    match account {
        Some(account) if !account.deleted => Ok(()),
        _ => Err(WebError::NotFound),
    }
}

/// Tenant-scoped actors only see users inside their own tenant (fail closed).
async fn require_user_visible(
    catalog: &dyn crate::catalog::CatalogStore,
    access: Option<&TenantAccess>,
    user_id: &str,
) -> Result<(), WebError> {
    match access {
        None | Some(TenantAccess::All) => Ok(()),
        Some(TenantAccess::Tenant(tenant)) => {
            let membership = catalog
                .get_membership(user_id.to_string(), tenant.clone())
                .await
                .map_err(WebError::Internal)?;
            match membership {
                Some(row) if row.status == crate::catalog::MembershipStatus::Active => Ok(()),
                _ => Err(WebError::NotFound),
            }
        }
    }
}

/// `GET /admin/users/{id}/apps` — grants of one user for the effective tenant.
pub(super) async fn list_user_apps(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(apps): State<SharedAppCatalog>,
    State(products): State<crate::SharedProductRegistry>,
    State(users): State<SharedUsers>,
    State(scope): State<SharedTenantScope>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.user.access")?;
    require_known_user(users.as_ref(), &id).await?;
    let access = actor_access(&user, &scope)?;
    require_user_visible(catalog.as_ref(), access.as_ref(), &id).await?;
    let tenant = effective_grant_tenant(access.as_ref());
    let rows = catalog
        .list_app_grants(id.clone())
        .await
        .map_err(WebError::Internal)?;
    let target = users
        .find_by_id(&id)
        .await
        .map_err(WebError::from)?
        .ok_or(WebError::NotFound)?;
    products.ensure_fresh(std::time::Duration::from_secs(5)).await.map_err(WebError::Internal)?;
    let product_catalog = products.snapshot();
    let effective = granted_app_keys(
        catalog.as_ref(),
        apps.as_ref(),
        product_catalog.as_ref(),
        scope.as_ref(),
        &target,
        tenant.as_deref(),
    )
    .await?;
    let product_ids = match tenant.as_deref() {
        Some(tenant) => catalog
            .list_tenant_products(tenant.to_string())
            .await
            .map_err(WebError::Internal)?,
        None => Vec::new(),
    };
    products.ensure_fresh(std::time::Duration::from_secs(5)).await.map_err(WebError::Internal)?;
    let product_catalog = products.snapshot();
    let available = match access.as_ref() {
        // A deployment-wide operator sees the whole catalog as assignable; a
        // tenant context narrows to that tenant's product entitlement.
        Some(crate::tenant::TenantAccess::All) => apps.keys().map(str::to_string).collect(),
        _ => crate::entitlement::entitled_app_keys(
            product_catalog.as_ref(),
            scope.as_ref(),
            &product_ids,
            apps.as_ref(),
        ),
    };
    let available = app_summary(apps.as_ref(), &available);
    Ok(Json(json!({
        "user_id": id,
        "tenant_id": tenant,
        "grants": rows,
        "granted": effective.iter().cloned().collect::<Vec<_>>(),
        "apps": app_summary(apps.as_ref(), &effective),
        "available": available,
        "is_super_admin": target.is_super_admin,
    })))
}

/// `POST /admin/users/{id}/apps` — grant one catalog application.
///
/// A grant change bumps the permission version and revokes the user's sessions
/// through the existing invalidation path (stale sessions re-resolve).
pub(super) async fn assign_user_app(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(apps): State<SharedAppCatalog>,
    State(products): State<crate::SharedProductRegistry>,
    State(users): State<SharedUsers>,
    State(inv): State<SharedInvalidation>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Json(input): Json<GrantAppIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.user.update")?;
    require_known_user(users.as_ref(), &id).await?;
    let access = actor_access(&user, &scope)?;
    require_user_visible(catalog.as_ref(), access.as_ref(), &id).await?;
    let app_key = input.app_key.trim().to_string();
    if !apps.contains(&app_key) {
        return Err(WebError::BadRequest("invalid_app".into()));
    }
    let (grant_scope, tenant_id) = resolve_grant_target(
        &user,
        &scope,
        input.scope.as_deref(),
        input.tenant_id.as_deref(),
    )?;
    if let Some(tenant) = tenant_id.as_deref() {
        match catalog.get_tenant(tenant.to_string()).await {
            Ok(Some(record)) if record.status == crate::catalog::TenantStatus::Active => {}
            Ok(Some(_)) => return Err(WebError::Forbidden("tenant_disabled".into())),
            Ok(None) => return Err(WebError::NotFound),
            Err(error) => return Err(WebError::Internal(error)),
        }
    }
    if grant_scope == AppGrantScope::Tenant {
        let tenant_id = tenant_id
            .clone()
            .ok_or_else(|| WebError::BadRequest("tenant_required".into()))?;
        let product_ids = catalog
            .list_tenant_products(tenant_id)
            .await
            .map_err(WebError::Internal)?;
        products.ensure_fresh(std::time::Duration::from_secs(5)).await.map_err(WebError::Internal)?;
        let product_catalog = products.snapshot();
        let entitled = crate::entitlement::entitled_app_keys(
            product_catalog.as_ref(),
            scope.as_ref(),
            &product_ids,
            apps.as_ref(),
        );
        if !entitled.contains(&app_key) {
            return Err(WebError::BadRequest("app_not_in_product".into()));
        }
    }
    let row = AppGrantRecord::new(
        id.clone(),
        app_key.clone(),
        grant_scope,
        tenant_id.clone(),
        crate::catalog::now_unix_ms(),
    )
    .map_err(WebError::BadRequest)?;
    catalog
        .save_app_grant(row.clone())
        .await
        .map_err(WebError::Internal)?;
    let _ = inv.bump_perm_version(&id).await;
    inv.revoke_user_sessions(&id)
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.user_apps",
        Some(&app_key),
        "grant",
        None,
        serde_json::to_value(&row).ok(),
    )
    .await?;
    Ok(Json(json!({ "ok": true, "data": row })))
}

/// `DELETE /admin/users/{id}/apps/{app_key}` — remove one grant.
pub(super) async fn remove_user_app(
    user: CurrentUser,
    Path((id, app_key)): Path<(String, String)>,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(inv): State<SharedInvalidation>,
    State(scope): State<SharedTenantScope>,
    axum::extract::Query(query): axum::extract::Query<GrantQuery>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.user.update")?;
    require_known_user(users.as_ref(), &id).await?;
    let access = actor_access(&user, &scope)?;
    require_user_visible(catalog.as_ref(), access.as_ref(), &id).await?;
    let (grant_scope, tenant_id) = resolve_grant_target(
        &user,
        &scope,
        query.scope.as_deref(),
        query.tenant_id.as_deref(),
    )?;
    catalog
        .delete_app_grant(id.clone(), grant_scope, tenant_id.clone(), app_key.clone())
        .await
        .map_err(WebError::Internal)?;
    let _ = inv.bump_perm_version(&id).await;
    inv.revoke_user_sessions(&id)
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.user_apps",
        Some(&app_key),
        "revoke",
        None,
        Some(json!({
            "user_id": id,
            "scope": grant_scope.as_str(),
            "tenant_id": tenant_id,
        })),
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

/// Session product scope resolved at login: one product binds directly,
/// several go to the picker, none means the account has nothing to enter.
#[derive(Debug)]
pub(super) struct ProductBinding {
    pub product_id: Option<String>,
    pub products: Vec<Value>,
    pub selection_required: bool,
}

fn product_summary(product: &crate::product_catalog::Product) -> Value {
    json!({
        "id": product.id,
        "title": product.title,
        "title_i18n": product.title_i18n,
        "icon": product.icon,
        "sort": product.sort,
        "home_path": product.home_path,
        "apps": product.apps,
    })
}

/// Candidate products of the session, derived from the roles the actor's
/// membership actually lists (design §9.2).
///
/// - `is_super_admin`: the whole catalog — the single root exception. Neither
///   grants nor roles are read, and the tenant product assignment does not cap
///   it.
/// - otherwise: [`role_product_ids`](crate::role_product::role_product_ids) ∩
///   catalog. A tenant binding additionally ∩
///   [`CatalogStore::list_tenant_products`] — a role of a product the tenant is
///   not assigned grants nothing. Both tenant-owned reads run under the session
///   tenant context so Postgres RLS sees the tenant.
///
/// Candidates are ordered by `sort`, then `id`; one binds directly, several go
/// to the picker, zero is `no_product_granted` — login fails closed. Binding
/// grants nothing; it only narrows the view.
pub(super) async fn resolve_login_product_binding(
    catalog: &dyn crate::catalog::CatalogStore,
    products: &crate::product_catalog::ProductCatalog,
    user: &UserAccount,
    binding: &TenantBinding,
) -> Result<ProductBinding, WebError> {
    // TODO(T23): the empty-catalog fallback (single-tenant deployments shipped
    // without a product catalog) is owned by T23, which removes this branch
    // together with the remaining application scope. Kept here so T13 does not
    // overlap R5.
    if products.entries().is_empty() {
        return Ok(ProductBinding {
            product_id: None,
            products: Vec::new(),
            selection_required: false,
        });
    }
    let allowed: Option<BTreeSet<String>> = if is_super_admin(user) {
        None
    } else {
        Some(match binding {
            TenantBinding::Global => crate::role_product::role_product_ids(catalog, &user.id, None)
                .await
                .map_err(WebError::Internal)?,
            TenantBinding::Tenant { tenant_id } => {
                let context = forge_kernel::core::TenantId::new(tenant_id.clone())
                    .map(forge_kernel::core::TenantContext::Tenant)
                    .map_err(|error| WebError::BadRequest(format!("invalid tenant: {error}")))?;
                forge_kernel::core::with_tenant(context, async {
                    let roles = crate::role_product::role_product_ids(
                        catalog,
                        &user.id,
                        Some(tenant_id.as_str()),
                    )
                    .await?;
                    let assigned: BTreeSet<String> = catalog
                        .list_tenant_products(tenant_id.clone())
                        .await?
                        .into_iter()
                        .collect();
                    Ok::<BTreeSet<String>, String>(roles.intersection(&assigned).cloned().collect())
                })
                .await
                .map_err(WebError::Internal)?
            }
        })
    };
    let mut candidates: Vec<crate::product_catalog::Product> = products
        .entries()
        .iter()
        .filter(|product| {
            allowed
                .as_ref()
                .is_none_or(|allowed| allowed.contains(&product.id))
        })
        .cloned()
        .collect();
    candidates.sort_by(|a, b| a.sort.cmp(&b.sort).then_with(|| a.id.cmp(&b.id)));
    if candidates.is_empty() {
        return Err(WebError::Forbidden(NO_PRODUCT_GRANTED.into()));
    }
    let selection_required = candidates.len() > 1;
    Ok(ProductBinding {
        product_id: if selection_required {
            None
        } else {
            Some(candidates[0].id.clone())
        },
        products: candidates.iter().map(product_summary).collect(),
        selection_required,
    })
}

#[derive(Deserialize)]
pub(super) struct BindProductIn {
    product_id: String,
}

/// `POST /admin/session/product` — bind (and rotate) the session's product.
pub(super) async fn bind_session_product(
    user: CurrentUser,
    headers: http::HeaderMap,
    State(catalog): State<SharedCatalog>,
    State(products): State<crate::SharedProductRegistry>,
    State(sessions): State<SharedSessions>,
    State(cookie): State<super::SecureSessionCookie>,
    Json(input): Json<BindProductIn>,
) -> Result<Response, WebError> {
    super::auth::require_same_origin(&headers)?;
    products
        .ensure_fresh(std::time::Duration::from_secs(5))
        .await
        .map_err(WebError::Internal)?;
    let product_catalog = products.snapshot();
    let binding = match &user.tenant {
        TenantBinding::Global => TenantBinding::Global,
        TenantBinding::Tenant { tenant_id } => TenantBinding::tenant(tenant_id.as_str()),
    };
    let outcome = resolve_login_product_binding(
        catalog.as_ref(),
        product_catalog.as_ref(),
        &user.user,
        &binding,
    )
    .await?;
    let product_id = input.product_id.trim().to_string();
    let Some(card) = outcome
        .products
        .iter()
        .find(|card| card.get("id").and_then(Value::as_str) == Some(product_id.as_str()))
    else {
        return Err(WebError::Forbidden("product_not_granted".into()));
    };
    let home_path = card.get("home_path").cloned();

    let current = sessions
        .get(&user.session_id)
        .await
        .map_err(WebError::from)?
        .ok_or_else(|| WebError::Unauthorized("session missing".into()))?;
    let now = unix_now();
    let new_id = new_session_id();
    let rotated = SessionRecord {
        session_id: new_id.clone(),
        user_id: current.user_id,
        permissions: user.user.permissions.clone(),
        perm_version: user.user.perm_version,
        entry_id: current.entry_id,
        created_at_unix: now,
        expires_at_unix: current.expires_at_unix,
        tenant: current.tenant.clone(),
        app_key: None,
        product_id: Some(product_id.clone()),
    };
    sessions.create(rotated).await.map_err(WebError::from)?;
    sessions
        .delete(&user.session_id)
        .await
        .map_err(WebError::from)?;
    let max_age = current
        .expires_at_unix
        .map(|exp| exp.saturating_sub(now))
        .unwrap_or(60 * 60 * 12);
    json_response_with_cookie(
        &json!({
            "ok": true,
            "product_id": product_id,
            "home_path": home_path,
            "expires_at": current.expires_at_unix,
        }),
        set_session_cookie(&new_id, max_age, cookie.0),
    )
}

/// `GET /admin/products/mine` — products this session may enter.
pub(super) async fn list_my_products(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(products): State<crate::SharedProductRegistry>,
) -> Result<Json<Value>, WebError> {
    products
        .ensure_fresh(std::time::Duration::from_secs(5))
        .await
        .map_err(WebError::Internal)?;
    let product_catalog = products.snapshot();
    let binding = match &user.tenant {
        TenantBinding::Global => TenantBinding::Global,
        TenantBinding::Tenant { tenant_id } => TenantBinding::tenant(tenant_id.as_str()),
    };
    let items = match resolve_login_product_binding(
        catalog.as_ref(),
        product_catalog.as_ref(),
        &user.user,
        &binding,
    )
    .await
    {
        Ok(outcome) => outcome.products,
        Err(WebError::Forbidden(_)) => Vec::new(),
        Err(error) => return Err(error),
    };
    Ok(Json(json!({
        "data": items,
        "product_id": user.product_id,
        "product_selection_required": user.product_id.is_none() && !items.is_empty(),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_catalog::{MemoryAppAccessPolicy, SingleAppPolicy};
    use crate::catalog::app_grants::AppGrantStore;
    use crate::catalog::{CatalogStore, MemoryCatalog, TenantRecord, TenantStatus, TenantStore};
    use forge_admin_runtime::i18n_map;
    use forge_auth::{MemorySessionStore, SessionStore, UserAccount, UserStatus};
    use forge_kernel::core::AttrMap;
    use forge_kernel::module::{ModuleDescriptor, ModuleKind};
    use std::sync::Arc;

    fn account(id: &str, platform: bool) -> UserAccount {
        UserAccount {
            id: id.into(),
            username: id.into(),
            password: "x".into(),
            status: UserStatus::Active,
            permissions: vec![],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "en-US".into(),
            is_super_admin: platform,
        }
    }

    fn surface(title: &str, home: &str, sort: i32) -> forge_admin_runtime::ApplicationSurface {
        forge_admin_runtime::ApplicationSurface {
            title: title.into(),
            title_i18n: i18n_map(title, title),
            icon: None,
            sort,
            home_path: home.into(),
        includes: forge_admin_runtime::ShellIncludes::default(),
        }
    }

    fn catalog() -> AppCatalog {
        let descriptors = vec![
            ModuleDescriptor::new("forge.module.system").module_kind(ModuleKind::Platform),
            ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App),
        ];
        let surfaces = vec![
            (
                "forge.module.system".into(),
                surface("platform", "/dashboard", 900),
            ),
            ("forge.module.mall".into(), surface("mall", "/biz/mall", 10)),
        ];
        AppCatalog::build(&descriptors, &surfaces).expect("catalog")
    }

    fn empty_products(apps: &AppCatalog) -> crate::product_catalog::ProductCatalog {
        crate::product_catalog::ProductCatalog::build(vec![], apps).unwrap()
    }

    fn scope_single() -> crate::tenant::TenantScope {
        crate::tenant::TenantScope::Single
    }

    async fn grant(catalog: &MemoryCatalog, user: &str, app: &str, tenant: Option<&str>) {
        let scope = if tenant.is_some() {
            AppGrantScope::Tenant
        } else {
            AppGrantScope::Deployment
        };
        catalog
            .save_app_grant(
                AppGrantRecord::new(user, app, scope, tenant.map(str::to_string), 0).unwrap(),
            )
            .await
            .unwrap();
    }

    async fn seed_tenant(catalog: &MemoryCatalog, id: &str) {
        catalog
            .save_tenant(TenantRecord {
                id: id.into(),
                name: id.into(),
                status: TenantStatus::Active,
                description: None,
                created_at: 0,
                updated_at: 0,
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn zero_grants_rejects_login() {
        let memory = MemoryCatalog::new();
        let apps = catalog();
        let err = resolve_login_app_binding(
            &memory,
            &apps,
            &empty_products(&apps),
            &SingleAppPolicy,
            &scope_single(),
            &account("u1", false),
            &TenantBinding::tenant("default"),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains(NO_APP_GRANTED), "{err:?}");
    }

    #[tokio::test]
    async fn single_grant_binds_directly() {
        let memory = MemoryCatalog::new();
        let apps = catalog();
        grant(&memory, "u1", "forge.app.mall", Some("default")).await;
        let binding = resolve_login_app_binding(
            &memory,
            &apps,
            &empty_products(&apps),
            &SingleAppPolicy,
            &scope_single(),
            &account("u1", false),
            &TenantBinding::tenant("default"),
        )
        .await
        .expect("binding");
        assert_eq!(binding.app_key.as_deref(), Some("forge.app.mall"));
        assert!(!binding.selection_required);
        assert_eq!(binding.applications.len(), 1);
        assert_eq!(binding.applications[0]["home_path"], "/biz/mall");
    }

    #[tokio::test]
    async fn multi_app_disabled_multiple_business_grants_fail_login() {
        let memory = MemoryCatalog::new();
        let descriptors = vec![
            ModuleDescriptor::new("forge.module.system").module_kind(ModuleKind::Platform),
            ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App),
            ModuleDescriptor::new("forge.module.cms").module_kind(ModuleKind::App),
        ];
        let surfaces = vec![
            (
                "forge.module.system".into(),
                surface("platform", "/dashboard", 1),
            ),
            ("forge.module.mall".into(), surface("mall", "/biz/mall", 2)),
            ("forge.module.cms".into(), surface("cms", "/content/cms", 3)),
        ];
        let apps = AppCatalog::build(&descriptors, &surfaces).expect("catalog");
        grant(&memory, "u1", "forge.app.mall", Some("default")).await;
        grant(&memory, "u1", "forge.app.cms", Some("default")).await;
        grant(&memory, "u1", "forge.app.platform", Some("default")).await;
        let err = resolve_login_app_binding(
            &memory,
            &apps,
            &empty_products(&apps),
            &SingleAppPolicy,
            &scope_single(),
            &account("u1", false),
            &TenantBinding::tenant("default"),
        )
        .await
        .unwrap_err();
        assert!(
            format!("{err:?}").contains("multi_app_disabled_multiple_grants"),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn multi_app_enabled_returns_picker_for_several_grants() {
        let memory = MemoryCatalog::new();
        let apps = catalog();
        grant(&memory, "u1", "forge.app.mall", Some("default")).await;
        grant(&memory, "u1", "forge.app.platform", Some("default")).await;
        let binding = resolve_login_app_binding(
            &memory,
            &apps,
            &empty_products(&apps),
            &MemoryAppAccessPolicy(true),
            &scope_single(),
            &account("u1", false),
            &TenantBinding::tenant("default"),
        )
        .await
        .expect("binding");
        assert!(binding.app_key.is_none());
        assert!(binding.selection_required);
        assert_eq!(binding.applications.len(), 2);
    }

    #[tokio::test]
    async fn global_session_skips_business_app() {
        let memory = MemoryCatalog::new();
        let apps = catalog();
        grant(&memory, "admin", "forge.app.mall", Some("default")).await;
        let binding = resolve_login_app_binding(
            &memory,
            &apps,
            &empty_products(&apps),
            &MemoryAppAccessPolicy(true),
            &scope_single(),
            &account("admin", true),
            &TenantBinding::Global,
        )
        .await
        .expect("binding");
        assert!(binding.app_key.is_none());
        assert!(binding.applications.is_empty());
    }

    #[tokio::test]
    async fn platform_admin_implicitly_holds_every_app() {
        let memory = MemoryCatalog::new();
        let apps = catalog();
        let keys = granted_app_keys(&memory, &apps, &empty_products(&apps), &scope_single(), &account("admin", true), Some("default"))
            .await
            .unwrap();
        assert_eq!(keys.len(), 2);
    }

    #[tokio::test]
    async fn platform_admin_binds_platform_without_picker() {
        let memory = MemoryCatalog::new();
        let apps = catalog();
        let binding = resolve_login_app_binding(
            &memory,
            &apps,
            &empty_products(&apps),
            &MemoryAppAccessPolicy(true),
            &scope_single(),
            &account("admin", true),
            &TenantBinding::tenant("default"),
        )
        .await
        .expect("binding");
        assert_eq!(
            binding.app_key.as_deref(),
            Some(crate::app_catalog::PLATFORM_APP_KEY)
        );
        assert!(!binding.selection_required);
        assert_eq!(binding.applications.len(), 2);
        assert!(binding
            .applications
            .iter()
            .any(|row| row["app_key"] == "forge.app.mall"));
    }

    #[tokio::test]
    async fn platform_admin_ignores_multi_app_disabled_multiple_business() {
        let memory = MemoryCatalog::new();
        let descriptors = vec![
            ModuleDescriptor::new("forge.module.system").module_kind(ModuleKind::Platform),
            ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App),
            ModuleDescriptor::new("forge.module.cms").module_kind(ModuleKind::App),
        ];
        let surfaces = vec![
            (
                "forge.module.system".into(),
                surface("platform", "/dashboard", 1),
            ),
            ("forge.module.mall".into(), surface("mall", "/biz/mall", 2)),
            ("forge.module.cms".into(), surface("cms", "/content/cms", 3)),
        ];
        let apps = AppCatalog::build(&descriptors, &surfaces).expect("catalog");
        let binding = resolve_login_app_binding(
            &memory,
            &apps,
            &empty_products(&apps),
            &SingleAppPolicy,
            &scope_single(),
            &account("admin", true),
            &TenantBinding::tenant("default"),
        )
        .await
        .expect("platform admin must not hit multi_app_disabled_multiple_grants");
        assert_eq!(
            binding.app_key.as_deref(),
            Some(crate::app_catalog::PLATFORM_APP_KEY)
        );
        assert!(!binding.selection_required);
    }

    #[tokio::test]
    async fn tenant_switch_drops_the_grant() {
        let memory = MemoryCatalog::new();
        seed_tenant(&memory, "a").await;
        seed_tenant(&memory, "b").await;
        let apps = catalog();
        grant(&memory, "u1", "forge.app.mall", Some("a")).await;
        let in_a = granted_app_keys(&memory, &apps, &empty_products(&apps), &scope_single(), &account("u1", false), Some("a"))
            .await
            .unwrap();
        let in_b = granted_app_keys(&memory, &apps, &empty_products(&apps), &scope_single(), &account("u1", false), Some("b"))
            .await
            .unwrap();
        assert!(in_a.contains("forge.app.mall"));
        assert!(in_b.is_empty());
    }

    #[tokio::test]
    async fn bind_rotates_and_requires_a_grant() {
        let memory = Arc::new(MemoryCatalog::new());
        let store: Arc<dyn CatalogStore> = memory.clone();
        let apps = Arc::new(catalog());
        let sessions = Arc::new(MemorySessionStore::new());
        sessions
            .create(SessionRecord {
                session_id: "s-old".into(),
                user_id: "u1".into(),
                permissions: vec![],
                perm_version: 1,
                entry_id: Some("admin".into()),
                created_at_unix: unix_now(),
                expires_at_unix: Some(unix_now() + 600),
                tenant: TenantBinding::tenant("default"),
                app_key: None,
            product_id: None,
            })
            .await
            .unwrap();
        let actor = CurrentUser {
            session_id: "s-old".into(),
            user: account("u1", false),
            identity: Default::default(),
            tenant: TenantBinding::tenant("default"),
            app_key: None,
        product_id: None,
        };
        let mut headers = http::HeaderMap::new();
        headers.insert(http::header::HOST, "localhost:3020".parse().unwrap());
        headers.insert(
            http::header::ORIGIN,
            "http://localhost:3020".parse().unwrap(),
        );

        let err = bind_session_app(
            actor.clone(),
            headers.clone(),
            State(store.clone()),
            State(apps.clone() as SharedAppCatalog),
            State(std::sync::Arc::new(
                crate::product_catalog::ProductRegistry::from_catalog(empty_products(apps.as_ref())),
            )),
            State(std::sync::Arc::new(scope_single())),
            State(sessions.clone() as SharedSessions),
            State(super::super::SecureSessionCookie(false)),
            Json(BindAppIn {
                app_key: "forge.app.mall".into(),
            }),
        )
        .await
        .expect_err("not granted");
        assert!(format!("{err:?}").contains("app_not_granted"), "{err:?}");

        grant(memory.as_ref(), "u1", "forge.app.mall", Some("default")).await;
        let resp = bind_session_app(
            actor,
            headers,
            State(store),
            State(apps.clone() as SharedAppCatalog),
            State(std::sync::Arc::new(
                crate::product_catalog::ProductRegistry::from_catalog(empty_products(apps.as_ref())),
            )),
            State(std::sync::Arc::new(scope_single())),
            State(sessions.clone() as SharedSessions),
            State(super::super::SecureSessionCookie(false)),
            Json(BindAppIn {
                app_key: "forge.app.mall".into(),
            }),
        )
        .await
        .expect("bind");
        assert_eq!(resp.status(), http::StatusCode::OK);
        assert!(sessions.get("s-old").await.unwrap().is_none());
        let list = sessions.list_sessions().await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].app_key.as_deref(), Some("forge.app.mall"));
    }

    #[tokio::test]
    async fn bind_rejects_missing_origin_and_global_session() {
        let memory: Arc<dyn CatalogStore> = Arc::new(MemoryCatalog::new());
        let apps = Arc::new(catalog());
        let sessions = Arc::new(MemorySessionStore::new());
        let actor = CurrentUser {
            session_id: "s1".into(),
            user: account("admin", true),
            identity: Default::default(),
            tenant: TenantBinding::Global,
            app_key: None,
        product_id: None,
        };
        let err = bind_session_app(
            actor,
            http::HeaderMap::new(),
            State(memory),
            State(apps.clone() as SharedAppCatalog),
            State(std::sync::Arc::new(
                crate::product_catalog::ProductRegistry::from_catalog(empty_products(apps.as_ref())),
            )),
            State(std::sync::Arc::new(scope_single())),
            State(sessions.clone() as SharedSessions),
            State(super::super::SecureSessionCookie(false)),
            Json(BindAppIn {
                app_key: "forge.app.mall".into(),
            }),
        )
        .await
        .expect_err("origin required");
        assert!(matches!(err, WebError::Forbidden(_)), "{err:?}");
    }

    async fn entitlement_fixture() -> (
        MemoryCatalog,
        AppCatalog,
        crate::product_catalog::ProductCatalog,
    ) {
        use crate::product_catalog::{Product, ProductCatalog};
        let descriptors = vec![
            ModuleDescriptor::new("forge.module.system").module_kind(ModuleKind::Platform),
            ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App),
            ModuleDescriptor::new("forge.module.cms").module_kind(ModuleKind::App),
        ];
        let surfaces = vec![
            (
                "forge.module.system".into(),
                surface("platform", "/dashboard", 1),
            ),
            ("forge.module.mall".into(), surface("mall", "/biz/mall", 2)),
            ("forge.module.cms".into(), surface("cms", "/content/cms", 3)),
        ];
        let apps = AppCatalog::build(&descriptors, &surfaces).unwrap();
        let products = ProductCatalog::build(
            vec![Product {
                id: "commerce.suite".into(),
                title: "商城".into(),
                title_i18n: Default::default(),
                apps: vec!["forge.app.mall".into()],
                includes: Vec::new(),
                features: Vec::new(),
                ..Default::default()
            }],
            &apps,
        )
        .unwrap();
        let catalog = MemoryCatalog::default();
        catalog
            .update_tenant_with_products(
                TenantRecord {
                    id: "t1".into(),
                    name: "T1".into(),
                    status: TenantStatus::Active,
                    description: None,
                    created_at: 0,
                    updated_at: 0,
                },
                vec!["commerce.suite".into()],
                Vec::new(),
            )
            .await
            .unwrap();
        (catalog, apps, products)
    }

    #[tokio::test]
    async fn tenant_without_product_has_no_apps() {
        let (catalog, apps, products) = entitlement_fixture().await;
        catalog
            .save_tenant(TenantRecord {
                id: "t2".into(),
                name: "T2".into(),
                status: TenantStatus::Active,
                description: None,
                created_at: 0,
                updated_at: 0,
            })
            .await
            .unwrap();
        let keys = granted_app_keys(
            &catalog,
            &apps,
            &products,
            &crate::tenant::TenantScope::Multi,
            &account("u1", false),
            Some("t2"),
        )
        .await
        .unwrap();
        assert!(keys.is_empty());
    }

    #[tokio::test]
    async fn deployment_grant_is_filtered_by_product() {
        let (catalog, apps, products) = entitlement_fixture().await;
        catalog
            .save_app_grant(
                AppGrantRecord::new(
                    "u1",
                    "forge.app.mall",
                    AppGrantScope::Deployment,
                    None,
                    0,
                )
                .unwrap(),
            )
            .await
            .unwrap();
        catalog
            .save_app_grant(
                AppGrantRecord::new(
                    "u1",
                    "forge.app.cms",
                    AppGrantScope::Deployment,
                    None,
                    0,
                )
                .unwrap(),
            )
            .await
            .unwrap();
        let keys = granted_app_keys(
            &catalog,
            &apps,
            &products,
            &crate::tenant::TenantScope::Multi,
            &account("u1", false),
            Some("t1"),
        )
        .await
        .unwrap();
        assert!(keys.contains("forge.app.mall"));
        assert!(!keys.contains("forge.app.cms"));
    }

    #[test]
    fn deployment_grant_requires_platform_domain() {
        let mut user = account("u1", false);
        user.permissions = vec!["system.user.access".into()];
        let tenant_actor = CurrentUser {
            session_id: "s1".into(),
            user,
            identity: Default::default(),
            tenant: TenantBinding::tenant("t1"),
            app_key: None,
        product_id: None,
        };
        let scope = crate::tenant::TenantScope::Multi;
        let err = resolve_grant_target(&tenant_actor, &scope, Some("deployment"), None)
            .expect_err("tenant domain may not grant deployment scope");
        assert!(matches!(err, WebError::Forbidden(ref code) if code == "platform_domain_required"));

        let global_actor = CurrentUser {
            tenant: TenantBinding::Global,
            ..tenant_actor
        };
        let target = resolve_grant_target(&global_actor, &scope, Some("deployment"), None)
            .expect("platform domain grants deployment scope");
        assert!(matches!(target, (AppGrantScope::Deployment, None)));
    }

    fn product_apps() -> AppCatalog {
        let descriptors = vec![
            ModuleDescriptor::new("forge.module.system").module_kind(ModuleKind::Platform),
            ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App),
            ModuleDescriptor::new("forge.module.cms").module_kind(ModuleKind::App),
        ];
        let surfaces = vec![
            ("forge.module.system".into(), surface("platform", "/dashboard", 900)),
            ("forge.module.mall".into(), surface("mall", "/biz/mall", 10)),
            ("forge.module.cms".into(), surface("cms", "/content/cms", 20)),
        ];
        AppCatalog::build(&descriptors, &surfaces).expect("catalog")
    }

    fn two_products(apps: &AppCatalog) -> crate::product_catalog::ProductCatalog {
        crate::product_catalog::ProductCatalog::build(
            vec![
                crate::product_catalog::Product {
                    id: "commerce".into(),
                    title: "Commerce".into(),
                    apps: vec!["forge.app.mall".into()],
                    home_path: "/biz/mall".into(),
                    ..Default::default()
                },
                crate::product_catalog::Product {
                    id: "content".into(),
                    title: "Content".into(),
                    apps: vec!["forge.app.cms".into()],
                    home_path: "/content/cms".into(),
                    ..Default::default()
                },
            ],
            apps,
        )
        .expect("products")
    }

    /// Product entry resolution (design §9.2): login candidates are the catalog
    /// products of the roles the actor's membership actually lists, capped by
    /// the tenant's product assignment. Application grants no longer pick
    /// products.
    mod product_binding {
        use super::super::{resolve_login_product_binding, ProductBinding, NO_PRODUCT_GRANTED};
        use super::{account, grant, product_apps, two_products};
        use crate::app_catalog::AppCatalog;
        use crate::catalog::{
            active_membership, MembershipStatus, MembershipStore, MemoryCatalog, RoleRecord,
            RoleScope, RoleStore, TenantRecord, TenantStatus, TenantStore, UserTenantMembership,
        };
        use crate::product_catalog::{Product, ProductCatalog};
        use forge_auth::TenantBinding;
        use forge_web_axum::WebError;

        fn tenant_role(id: &str, tenant: &str, product: Option<&str>) -> RoleRecord {
            RoleRecord {
                id: id.into(),
                scope: RoleScope::Tenant,
                tenant_id: Some(tenant.into()),
                product_id: product.map(str::to_string),
                name: id.into(),
                ..Default::default()
            }
        }

        fn deployment_role(id: &str, product: &str) -> RoleRecord {
            RoleRecord {
                id: id.into(),
                scope: RoleScope::Deployment,
                product_id: Some(product.into()),
                system: true,
                name: id.into(),
                ..Default::default()
            }
        }

        async fn store_role(memory: &MemoryCatalog, role: RoleRecord) {
            memory.save_role(role).await.unwrap();
        }

        /// Assign the tenant's products; leaves its app grants untouched so a
        /// grant seeded afterwards survives the call.
        async fn assign_products(memory: &MemoryCatalog, tenant: &str, products: &[&str]) {
            memory
                .update_tenant_with_products(
                    TenantRecord {
                        id: tenant.into(),
                        name: tenant.into(),
                        status: TenantStatus::Active,
                        description: None,
                        created_at: 0,
                        updated_at: 0,
                    },
                    products.iter().map(|product| product.to_string()).collect(),
                    Vec::new(),
                )
                .await
                .unwrap();
        }

        async fn hold(memory: &MemoryCatalog, user: &str, tenant: &str, role_ids: &[&str]) {
            memory
                .save_membership(active_membership(
                    user,
                    tenant,
                    role_ids.iter().map(|id| id.to_string()).collect(),
                    None,
                ))
                .await
                .unwrap();
        }

        fn ids(binding: &ProductBinding) -> Vec<String> {
            binding
                .products
                .iter()
                .filter_map(|card| card["id"].as_str().map(str::to_string))
                .collect()
        }

        /// Two products whose `sort` order is the reverse of their id order, so
        /// the assertion below proves the ordering key.
        fn sorted_products(apps: &AppCatalog) -> ProductCatalog {
            ProductCatalog::build(
                vec![
                    Product {
                        id: "commerce".into(),
                        title: "Commerce".into(),
                        apps: vec!["forge.app.mall".into()],
                        sort: 20,
                        ..Default::default()
                    },
                    Product {
                        id: "content".into(),
                        title: "Content".into(),
                        apps: vec!["forge.app.cms".into()],
                        sort: 10,
                        ..Default::default()
                    },
                ],
                apps,
            )
            .expect("products")
        }

        #[tokio::test]
        async fn product_binding_single_role_candidate_binds_directly() {
            let memory = MemoryCatalog::new();
            let apps = product_apps();
            assign_products(&memory, "t1", &["commerce"]).await;
            store_role(&memory, tenant_role("t1-commerce", "t1", Some("commerce"))).await;
            hold(&memory, "u1", "t1", &["t1-commerce"]).await;

            let binding = resolve_login_product_binding(
                &memory,
                &two_products(&apps),
                &account("u1", false),
                &TenantBinding::tenant("t1"),
            )
            .await
            .unwrap();
            assert_eq!(binding.product_id.as_deref(), Some("commerce"));
            assert!(!binding.selection_required);
            assert_eq!(binding.products.len(), 1);
            assert_eq!(binding.products[0]["home_path"], "/biz/mall");
        }

        #[tokio::test]
        async fn product_binding_several_role_products_require_selection() {
            let memory = MemoryCatalog::new();
            let apps = product_apps();
            assign_products(&memory, "t1", &["commerce", "content"]).await;
            store_role(&memory, tenant_role("t1-commerce", "t1", Some("commerce"))).await;
            store_role(&memory, tenant_role("t1-content", "t1", Some("content"))).await;
            hold(&memory, "u1", "t1", &["t1-commerce", "t1-content"]).await;

            let binding = resolve_login_product_binding(
                &memory,
                &two_products(&apps),
                &account("u1", false),
                &TenantBinding::tenant("t1"),
            )
            .await
            .unwrap();
            assert!(binding.product_id.is_none());
            assert!(binding.selection_required);
            assert_eq!(ids(&binding), vec!["commerce", "content"]);
        }

        /// The role decides the entry; an application grant is not a product
        /// license and must not widen (or create) the candidate set.
        #[tokio::test]
        async fn product_candidates_follow_roles_not_app_grants() {
            let memory = MemoryCatalog::new();
            let apps = product_apps();
            assign_products(&memory, "t1", &["content"]).await;
            store_role(&memory, tenant_role("t1-content", "t1", Some("content"))).await;
            hold(&memory, "u1", "t1", &["t1-content"]).await;
            // The mall app belongs to `commerce`, which the member does not hold.
            grant(&memory, "u1", "forge.app.mall", Some("t1")).await;

            let binding = resolve_login_product_binding(
                &memory,
                &two_products(&apps),
                &account("u1", false),
                &TenantBinding::tenant("t1"),
            )
            .await
            .unwrap();
            assert_eq!(ids(&binding), vec!["content"]);
            assert_eq!(binding.product_id.as_deref(), Some("content"));
            assert!(!binding.selection_required);
        }

        /// The one root exception: the platform root enters every catalog
        /// product, ordered by `sort` then `id`, without any role, grant or
        /// tenant assignment read.
        #[tokio::test]
        async fn super_admin_sees_all_catalog_products_without_roles() {
            let memory = MemoryCatalog::new();
            let apps = product_apps();
            // A tenant cap that would empty a role-derived set must not apply.
            assign_products(&memory, "t1", &["commerce"]).await;

            let binding = resolve_login_product_binding(
                &memory,
                &sorted_products(&apps),
                &account("root", true),
                &TenantBinding::tenant("t1"),
            )
            .await
            .unwrap();
            assert!(binding.product_id.is_none());
            assert!(binding.selection_required);
            assert_eq!(ids(&binding), vec!["content", "commerce"]);
        }

        /// A role of a product the tenant is not assigned grants no entry.
        #[tokio::test]
        async fn tenant_products_cap_the_role_products() {
            let memory = MemoryCatalog::new();
            let apps = product_apps();
            assign_products(&memory, "t1", &["content"]).await;
            store_role(&memory, tenant_role("t1-commerce", "t1", Some("commerce"))).await;
            hold(&memory, "u1", "t1", &["t1-commerce"]).await;

            let err = resolve_login_product_binding(
                &memory,
                &two_products(&apps),
                &account("u1", false),
                &TenantBinding::tenant("t1"),
            )
            .await
            .unwrap_err();
            assert!(
                matches!(&err, WebError::Forbidden(code) if code == NO_PRODUCT_GRANTED),
                "{err:?}"
            );
        }

        /// A builtin / product-less role (and a role naming a product outside the
        /// catalog) yields no entry: a wildcard is not a product license.
        #[tokio::test]
        async fn role_without_product_grants_no_entry() {
            let memory = MemoryCatalog::new();
            let apps = product_apps();
            assign_products(&memory, "t1", &["commerce", "content"]).await;
            store_role(
                &memory,
                RoleRecord {
                    builtin: true,
                    ..tenant_role("builtin", "t1", None)
                },
            )
            .await;
            store_role(&memory, tenant_role("t1-legacy", "t1", None)).await;
            store_role(&memory, tenant_role("t1-ghost", "t1", Some("retired"))).await;
            hold(&memory, "u1", "t1", &["builtin", "t1-legacy", "t1-ghost"]).await;

            let err = resolve_login_product_binding(
                &memory,
                &two_products(&apps),
                &account("u1", false),
                &TenantBinding::tenant("t1"),
            )
            .await
            .unwrap_err();
            assert!(
                matches!(&err, WebError::Forbidden(code) if code == NO_PRODUCT_GRANTED),
                "{err:?}"
            );
        }

        /// Deployment domain: the platform membership's deployment roles decide;
        /// no membership at all fails closed.
        #[tokio::test]
        async fn product_binding_deployment_domain_uses_platform_roles() {
            let memory = MemoryCatalog::new();
            let apps = product_apps();
            store_role(&memory, deployment_role("sys:commerce", "commerce")).await;
            memory
                .save_membership(UserTenantMembership {
                    user_id: "u1".into(),
                    scope: RoleScope::Deployment,
                    tenant_id: None,
                    role_ids: vec!["sys:commerce".into()],
                    status: MembershipStatus::Active,
                    ..Default::default()
                })
                .await
                .unwrap();

            let binding = resolve_login_product_binding(
                &memory,
                &two_products(&apps),
                &account("u1", false),
                &TenantBinding::Global,
            )
            .await
            .unwrap();
            assert_eq!(binding.product_id.as_deref(), Some("commerce"));

            let err = resolve_login_product_binding(
                &memory,
                &two_products(&apps),
                &account("nobody", false),
                &TenantBinding::Global,
            )
            .await
            .unwrap_err();
            assert!(
                matches!(&err, WebError::Forbidden(code) if code == NO_PRODUCT_GRANTED),
                "{err:?}"
            );
        }

        /// The empty catalog branch (T23 owns its removal) still defers to the
        /// legacy application scope instead of rejecting the login.
        #[tokio::test]
        async fn empty_catalog_defers_to_the_legacy_scope() {
            let memory = MemoryCatalog::new();
            let apps = product_apps();
            let binding = resolve_login_product_binding(
                &memory,
                &crate::product_catalog::ProductCatalog::build(vec![], &apps).unwrap(),
                &account("u1", false),
                &TenantBinding::tenant("t1"),
            )
            .await
            .unwrap();
            assert!(binding.product_id.is_none());
            assert!(binding.products.is_empty());
            assert!(!binding.selection_required);
        }
    }
}
