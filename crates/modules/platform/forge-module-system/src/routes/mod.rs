//! System HTTP routes assembled by the host into the protected admin router.
//!
//! Handlers live in domain submodules; this module owns shared aliases/helpers
//! and the public/protected router assembly.

use crate::captcha::CaptchaSettings;
use crate::catalog::{CatalogStore, UserTenantMembership};
use axum::routing::{delete, get, post, put};
use axum::Router;
use forge_auth::{
    CurrentUser, PasswordHasher, SessionStore, UserAccount, UserDirectory, UserStatus,
};
use forge_kernel::core::SessionInvalidation;
use forge_web_axum::{PublicRouterContribution, RouteCatalog, RouterContribution, WebError};
use http::Method;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

pub type SharedCatalog = Arc<dyn CatalogStore>;
pub type SharedCaptchas = Arc<CaptchaSettings>;
pub type SharedUsers = Arc<dyn UserDirectory>;
pub type SharedSessions = Arc<dyn SessionStore>;
pub type SharedHasher = Arc<dyn PasswordHasher>;
pub type SharedInvalidation = Arc<dyn SessionInvalidation>;

mod activation;
mod api_keys;
mod apps;
mod approvals;
mod auth;
mod impersonation;
mod mfa;
mod monitor;
mod oidc_callback;
mod products;
mod security;
mod state;
mod system;
mod tenants;
mod tenant_owner;
mod scim;
mod saml_callback;
mod users;

pub use mfa::{SharedTotpVerifier, SharedWebAuthn};
pub use apps::{PRODUCT_SCOPE_DENIED, PRODUCT_SELECTION_REQUIRED};
pub use state::{
    PeerAddr, SecureSessionCookie, SharedAdminRuntime, SharedPermissionCodes, SharedPublisher,
    SharedScimStore, SharedTenantAttachments, SystemState, TenantAttachmentValidator,
    TrustForwarded,
};

pub(super) const LIST_PAGE: u64 = 20;

/// Resolve the client IP only from headers the deployment explicitly trusts.
/// Non-browser clients opt in to receiving the bearer token in the JSON body.
/// SPA clients never opt in, so the session stays HttpOnly-only.
pub(super) fn return_session_token(headers: &http::HeaderMap) -> bool {
    headers
        .get("x-forge-return-token")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes"
            )
        })
}

pub(super) fn client_ip(
    headers: &http::HeaderMap,
    peer: Option<std::net::SocketAddr>,
    trust_forwarded: bool,
) -> Option<String> {
    forge_web_axum::trusted_client_ip(headers, peer, trust_forwarded).map(|ip| ip.to_string())
}

pub(super) fn page_rows(
    rows: Vec<Value>,
    params: &BTreeMap<String, String>,
) -> Result<(Vec<Value>, u64), WebError> {
    let page = crate::paging::parse(params, LIST_PAGE)
        .map_err(|error| WebError::BadRequest(error.to_string()))?;
    Ok(crate::paging::page_values(rows, &page))
}

pub(super) fn page_records<T: serde::Serialize>(
    items: Vec<T>,
    params: &BTreeMap<String, String>,
) -> Result<(Vec<Value>, u64), WebError> {
    page_rows(crate::paging::serialize_all(items), params)
}

pub(super) use forge_auth::require_permission as require_perm;

#[cfg_attr(not(feature = "platform-console"), allow(dead_code))]
pub(super) fn require_any_perm(user: &CurrentUser, codes: &[&str]) -> Result<(), WebError> {
    let allowed = codes
        .iter()
        .any(|code| forge_auth::has_permission(user, code))
        || forge_auth::has_permission(user, "*");
    if allowed {
        Ok(())
    } else {
        Err(WebError::Forbidden("missing permission".into()))
    }
}

/// Wire projection of one account.
///
/// `role_ids` / `dept_id` come from the account's **membership** (ADR-031:
/// memberships are the assignment authority; there is no user-row role list).
/// A platform operator holds no membership, so both are empty.
pub(super) fn public_user(u: &UserAccount, membership: Option<&UserTenantMembership>) -> Value {
    json!({
        "id": u.id,
        "username": u.username,
        "status": match u.status { UserStatus::Active => "active", UserStatus::Disabled => "disabled" },
        "permissions": u.permissions,
        "perm_version": u.perm_version,
        "tenant": u.attrs.get(forge_kernel::core::TENANT_ATTR),
        "attrs": u.attrs.iter().map(|(k,v)| (k.to_string(), v.to_string())).collect::<BTreeMap<_,_>>(),
        "allowed_entries": u.allowed_entries,
        "locale": u.locale,
        "role_ids": membership.map(|m| m.role_ids.clone()).unwrap_or_default(),
        "dept_id": membership.and_then(|m| m.dept_id.clone()),
        "is_super_admin": u.is_super_admin,
    })
}

/// Response-side masking: a narrower data scope never sees plain personal
/// fields, while audits keep the raw value.
pub(super) fn masked_user(user: &CurrentUser, value: Value) -> Value {
    if user.user.is_super_admin {
        return value;
    }
    let scope = crate::data_authz::scope_from_attrs(&user.user.attrs);
    crate::data_authz::mask_user_attrs(value, scope.scope)
}

/// Which high-risk write this request is, if any.
fn approval_target(method: &Method, path: &str) -> Option<(&'static str, String)> {
    if method == Method::PUT {
        if let Some(id) = path.strip_prefix("/admin/users/") {
            if !id.is_empty() && !id.contains('/') {
                return Some(("user.super_admin.grant", id.to_string()));
            }
        }
    }
    if method == Method::POST && path == "/admin/roles" {
        return Some(("deployment.role.grant", "new".to_string()));
    }
    if method == Method::PUT {
        if let Some(id) = path.strip_prefix("/admin/roles/") {
            if !id.is_empty() {
                return Some(("deployment.role.grant", id.to_string()));
            }
        }
    }
    None
}

/// Four-eyes guard for the highest-risk control-plane writes.
///
/// Runs before the handler so the approval is consumed only when the guarded
/// write actually happens. Inactive unless `FORGE_APPROVAL_REQUIRED` is set.
pub(crate) async fn approval_guard(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    if !forge_admin_runtime::approvals::approval_required() {
        return next.run(req).await;
    }
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let Some((action, subject)) = approval_target(&method, &path) else {
        return next.run(req).await;
    };
    let approval_id = req
        .headers()
        .get("x-forge-approval-id")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    if let Err(error) =
        forge_admin_runtime::approvals::require_approval(action, &subject, approval_id.as_deref())
    {
        return error.into_response();
    }
    next.run(req).await
}

#[cfg(test)]
mod approval_guard_tests {
    use super::approval_target;
    use http::Method;

    #[test]
    fn only_high_risk_writes_need_an_approval() {
        assert_eq!(
            approval_target(&Method::PUT, "/admin/users/u-1"),
            Some(("user.super_admin.grant", "u-1".into()))
        );
        assert_eq!(
            approval_target(&Method::POST, "/admin/roles"),
            Some(("deployment.role.grant", "new".into()))
        );
        assert_eq!(
            approval_target(&Method::PUT, "/admin/roles/role-x"),
            Some(("deployment.role.grant", "role-x".into()))
        );
        assert_eq!(approval_target(&Method::GET, "/admin/users/u-1"), None);
        assert_eq!(approval_target(&Method::PUT, "/admin/users"), None);
        assert_eq!(approval_target(&Method::POST, "/admin/tenants"), None);
    }
}

#[cfg(test)]
mod approval_guard_http_tests {
    use super::approval_guard;
    use axum::body::to_bytes;
    use axum::middleware;
    use axum::routing::put;
    use axum::Router;
    use forge_admin_runtime::approvals;
    use tower::ServiceExt;

    fn app() -> Router {
        Router::new()
            .route("/admin/users/{id}", put(|| async { "updated" }))
            .layer(middleware::from_fn(approval_guard))
    }

    async fn call(approval_id: Option<&str>) -> (u16, String) {
        let mut request = axum::http::Request::builder()
            .method("PUT")
            .uri("/admin/users/u-1");
        if let Some(id) = approval_id {
            request = request.header("x-forge-approval-id", id);
        }
        let response = app()
            .oneshot(request.body(axum::body::Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status().as_u16();
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        (status, String::from_utf8_lossy(&body).to_string())
    }

    #[tokio::test]
    async fn a_guarded_write_needs_an_approved_request_and_consumes_it() {
        approvals::install_required(true);
        // No header → refused before the handler.
        let (status, body) = call(None).await;
        assert_eq!(status, 403, "{body}");
        assert!(body.contains("approval_required"), "{body}");

        // Approved by a different operator, then used exactly once.
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let id = {
            let mut store = approvals::global().lock().expect("approvals");
            let request = store.request("user.super_admin.grant", "u-1", "requester", now);
            store.approve(&request.id, "approver", now + 1).unwrap();
            request.id
        };
        let (status, body) = call(Some(&id)).await;
        assert_eq!(status, 200, "{body}");
        {
            let store = approvals::global().lock().expect("approvals");
            assert_eq!(
                store.get(&id).expect("row").status,
                approvals::ApprovalStatus::Consumed
            );
        }
        let (status, body) = call(Some(&id)).await;
        assert_eq!(status, 403, "{body}");
        assert!(body.contains("already_consumed"), "{body}");
    }
}

/// Public auth routes (state already applied).
pub fn public_routes(state: SystemState) -> PublicRouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/auth/login-config")
        .route(Method::GET, "/auth/captcha")
        .route(Method::POST, "/auth/captcha/verify")
        .route(Method::POST, "/auth/login")
        .route(Method::POST, "/auth/mfa/challenge")
        .route(Method::POST, "/auth/mfa/webauthn/assert/begin")
        .route(Method::POST, "/auth/mfa/webauthn/assert/finish")
        .route(Method::POST, "/auth/activation/accept");
    let catalog = catalog.route(Method::GET, "/auth/oidc/callback");
    let catalog = catalog.route(Method::POST, "/auth/saml/callback");
    let catalog = catalog.route(Method::GET, "/auth/oidc/start");
    let router = Router::new()
        .route("/auth/login-config", get(auth::login_config))
        .route("/auth/captcha", get(auth::captcha))
        .route("/auth/captcha/verify", post(auth::captcha_verify))
        .route("/auth/login", post(auth::login))
        .route("/auth/mfa/challenge", post(mfa::mfa_challenge))
        .route(
            "/auth/mfa/webauthn/assert/begin",
            post(mfa::webauthn_assert_begin),
        )
        .route(
            "/auth/mfa/webauthn/assert/finish",
            post(mfa::webauthn_assert_finish),
        )
        .route("/auth/activation/accept", post(activation::activation_accept))
        .route("/auth/oidc/callback", get(oidc_callback::oidc_callback))
        .route("/auth/oidc/start", get(oidc_callback::oidc_start))
        .route("/auth/saml/callback", post(saml_callback::saml_callback))
        .with_state(state);
    PublicRouterContribution::new(router, catalog)
}

/// Route metadata for protected system routes (also used by contract tests).
///
/// Platform-console routes (`/admin/tenants`, `/admin/product-catalog`, menu
/// management `/admin/menus*` except the tree) are compiled only with the
/// `platform-console` feature; kernel routes such as `/admin/menus/tree`,
/// `/admin/products/mine` and `/admin/session/product` are always present.
pub fn protected_route_catalog() -> RouteCatalog {
    #[cfg_attr(not(feature = "platform-console"), allow(unused_mut))]
    let mut catalog = RouteCatalog::new()
        .route(Method::GET, "/auth/me")
        .route(Method::POST, "/auth/logout")
        .route(Method::POST, "/auth/change-password")
        .route(Method::POST, "/auth/reauth")
        .route(Method::POST, "/auth/locale")
        .route(Method::GET, "/auth/mfa/status")
        .route(Method::POST, "/auth/mfa/totp/enroll")
        .route(Method::POST, "/auth/mfa/totp/confirm")
        .route(Method::POST, "/auth/mfa/totp/disable")
        .route(Method::POST, "/auth/mfa/webauthn/register/begin")
        .route(Method::POST, "/auth/mfa/webauthn/register/finish")
        .route(Method::POST, "/auth/mfa/webauthn/register/soft")
        .route(Method::DELETE, "/auth/mfa/webauthn/{id}")
        .route(Method::GET, "/admin/security/api-keys")
        .route(Method::POST, "/admin/security/api-keys")
        .route(Method::DELETE, "/admin/security/api-keys/{id}")
        .route(Method::GET, "/admin/access")
        .route(Method::GET, "/admin/menus/tree")
        .route(Method::GET, "/admin/dashboard")
        .route(Method::GET, "/admin/system/monitor")
        .route(Method::GET, "/admin/security/status")
        .route(Method::GET, "/admin/users")
        .route(Method::POST, "/admin/users")
        .route(Method::POST, "/admin/users/invite")
        .route(Method::POST, "/admin/users/{id}/resend-activation")
        .route(Method::PUT, "/admin/users/{id}")
        .route(Method::DELETE, "/admin/users/{id}")
        .route(Method::POST, "/admin/users/{id}/reset-password")
        .route(Method::GET, "/admin/users/{id}/product-access")
        .route(Method::GET, "/admin/roles")
        .route(Method::POST, "/admin/roles")
        .route(Method::PUT, "/admin/roles/{id}")
        .route(Method::DELETE, "/admin/roles/{id}")
        .route(Method::GET, "/admin/permission-codes")
        .route(Method::GET, "/admin/permission-tree")
        .route(Method::GET, "/admin/depts")
        .route(Method::POST, "/admin/depts")
        .route(Method::PUT, "/admin/depts/{id}")
        .route(Method::DELETE, "/admin/depts/{id}")
        .route(Method::GET, "/admin/dict-types")
        .route(Method::POST, "/admin/dict-types")
        .route(Method::PUT, "/admin/dict-types/{id}")
        .route(Method::DELETE, "/admin/dict-types/{id}")
        .route(Method::GET, "/admin/dict-items")
        .route(Method::POST, "/admin/dict-items")
        .route(Method::PUT, "/admin/dict-items/{id}")
        .route(Method::DELETE, "/admin/dict-items/{id}")
        .route(Method::GET, "/admin/login-logs")
        .route(Method::GET, "/admin/sessions")
        .route(Method::DELETE, "/admin/sessions/{id}")
        .route(Method::POST, "/admin/session/tenant")
        .route(Method::GET, "/admin/products/mine")
        .route(Method::POST, "/admin/session/product")
        .route(Method::POST, "/admin/session/base");
    #[cfg(feature = "platform-console")]
    {
        catalog = catalog
            .route(Method::GET, "/admin/tenants")
            .route(Method::POST, "/admin/tenants")
            .route(Method::PUT, "/admin/tenants/{id}")
            .route(Method::DELETE, "/admin/tenants/{id}")
            .route(Method::POST, "/admin/tenants/{id}/export")
            .route(Method::POST, "/admin/tenants/{id}/transfer-owner")
            .route(Method::POST, "/admin/tenants/{id}/suspend")
            .route(Method::POST, "/admin/tenants/{id}/resume")
            .route(Method::POST, "/admin/tenants/{id}/request-delete")
            .route(Method::POST, "/admin/tenants/{id}/cancel-delete")
            .route(Method::POST, "/admin/scim/Users")
            .route(Method::GET, "/admin/product-catalog")
            .route(Method::POST, "/admin/product-catalog")
            .route(Method::GET, "/admin/product-catalog/options")
            .route(Method::PUT, "/admin/product-catalog/{id}")
            .route(Method::DELETE, "/admin/product-catalog/{id}")
            .route(Method::GET, "/admin/menus")
            .route(Method::POST, "/admin/menus")
            .route(Method::PUT, "/admin/menus/{id}")
            .route(Method::DELETE, "/admin/menus/{id}")
            .route(Method::PUT, "/admin/menus/reorder")
            .route(Method::POST, "/admin/impersonation")
            .route(Method::DELETE, "/admin/impersonation")
            .route(Method::POST, "/admin/approvals")
            .route(Method::POST, "/admin/approvals/{id}/approve")
            .route(Method::POST, "/admin/approvals/{id}/reject");
    }
    catalog
}

/// Protected system routes (state already applied).
///
/// Admin CRUD meta/audit/saved-views are mounted by the host with `SharedAdmin`.
pub fn protected_routes(state: SystemState) -> RouterContribution {
    let catalog = protected_route_catalog();

    #[cfg_attr(not(feature = "platform-console"), allow(unused_mut))]
    let mut router = Router::new()
        .route("/auth/me", get(auth::me))
        .route("/auth/logout", post(auth::logout))
        .route("/auth/change-password", post(auth::change_password))
        .route("/auth/reauth", post(auth::reauth))
        .route("/auth/locale", post(auth::set_locale))
        .route("/admin/session/tenant", post(auth::bind_session_tenant))
        .route("/auth/mfa/status", get(mfa::mfa_status))
        .route("/auth/mfa/totp/enroll", post(mfa::totp_enroll))
        .route("/auth/mfa/totp/confirm", post(mfa::totp_confirm))
        .route("/auth/mfa/totp/disable", post(mfa::totp_disable))
        .route(
            "/auth/mfa/webauthn/register/begin",
            post(mfa::webauthn_register_begin),
        )
        .route(
            "/auth/mfa/webauthn/register/finish",
            post(mfa::webauthn_register_finish),
        )
        .route(
            "/auth/mfa/webauthn/register/soft",
            post(mfa::webauthn_register_soft),
        )
        .route("/auth/mfa/webauthn/{id}", delete(mfa::webauthn_revoke))
        .route(
            "/admin/security/api-keys",
            get(api_keys::list_keys).post(api_keys::issue_key),
        )
        .route(
            "/admin/security/api-keys/{id}",
            delete(api_keys::revoke_key),
        )
        .route("/admin/access", get(monitor::access_check_handler))
        .route("/admin/menus/tree", get(system::menus_tree))
        .route("/admin/dashboard", get(monitor::dashboard))
        .route("/admin/system/monitor", get(monitor::system_monitor))
        .route("/admin/security/status", get(security::security_status))
        .route(
            "/admin/users",
            get(users::list_users).post(users::create_user),
        )
        .route("/admin/users/invite", post(users::invite_platform_user))
        .route(
            "/admin/users/{id}/resend-activation",
            post(activation::resend_activation),
        )
        .route(
            "/admin/users/{id}",
            put(users::update_user).delete(users::delete_user),
        )
        .route(
            "/admin/users/{id}/reset-password",
            post(users::reset_password),
        )
        .route(
            "/admin/users/{id}/product-access",
            get(users::product_access),
        )
        .route(
            "/admin/roles",
            get(system::list_roles).post(system::save_role),
        )
        .route(
            "/admin/roles/{id}",
            put(system::save_role_put).delete(system::delete_role),
        )
        .route(
            "/admin/permission-codes",
            get(system::list_permission_codes),
        )
        .route("/admin/permission-tree", get(system::permission_tree))
        .route(
            "/admin/depts",
            get(system::list_depts).post(system::save_dept),
        )
        .route(
            "/admin/depts/{id}",
            put(system::save_dept_put).delete(system::delete_dept),
        )
        .route(
            "/admin/dict-types",
            get(system::list_dict_types).post(system::save_dict_type),
        )
        .route(
            "/admin/dict-types/{id}",
            put(system::save_dict_type_put).delete(system::delete_dict_type),
        )
        .route(
            "/admin/dict-items",
            get(system::list_dict_items).post(system::save_dict_item),
        )
        .route(
            "/admin/dict-items/{id}",
            put(system::save_dict_item_put).delete(system::delete_dict_item),
        )
        .route("/admin/login-logs", get(monitor::list_login_logs))
        .route("/admin/sessions", get(monitor::list_sessions))
        .route("/admin/sessions/{id}", delete(monitor::kick_session))
        .route("/admin/products/mine", get(apps::list_my_products))
        .route("/admin/session/product", post(apps::bind_session_product))
        .route("/admin/session/base", post(apps::clear_session_product));
    #[cfg(feature = "platform-console")]
    {
        router = router
            .route(
                "/admin/tenants",
                get(tenants::list_tenants).post(tenants::create_tenant),
            )
            .route(
                "/admin/tenants/{id}",
                put(tenants::update_tenant).delete(tenants::delete_tenant),
            )
            .route(
                "/admin/tenants/{id}/export",
                post(tenants::export_tenant),
            )
            .route(
                "/admin/tenants/{id}/transfer-owner",
                post(tenant_owner::transfer_owner),
            )
            .route(
                "/admin/tenants/{id}/suspend",
                post(tenants::suspend_tenant),
            )
            .route(
                "/admin/tenants/{id}/resume",
                post(tenants::resume_tenant),
            )
            .route(
                "/admin/tenants/{id}/request-delete",
                post(tenants::request_delete_tenant),
            )
            .route(
                "/admin/tenants/{id}/cancel-delete",
                post(tenants::cancel_delete_tenant),
            )
            .route("/admin/scim/Users", post(scim::upsert_user))
            .route(
                "/admin/product-catalog",
                get(products::list_products).post(products::create_product),
            )
            .route(
                "/admin/product-catalog/options",
                get(products::product_options),
            )
            .route(
                "/admin/product-catalog/{id}",
                put(products::update_product).delete(products::delete_product),
            )
            .route("/admin/menus/reorder", put(system::reorder_menus))
            .route(
                "/admin/menus",
                get(system::list_menus_admin).post(system::save_menu),
            )
            .route(
                "/admin/menus/{id}",
                put(system::save_menu_put).delete(system::delete_menu),
            )
            .route(
                "/admin/impersonation",
                post(impersonation::start).delete(impersonation::end),
            )
            .route("/admin/approvals", post(approvals::create))
            .route("/admin/approvals/{id}/approve", post(approvals::approve))
            .route("/admin/approvals/{id}/reject", post(approvals::reject));
    }
    let router = router
        .with_state(state)
        .layer(axum::middleware::from_fn(approval_guard));
    RouterContribution::new(router, catalog)
}

#[cfg(test)]
mod client_ip_tests {
    use super::{client_ip, return_session_token};
    use axum::http::{HeaderMap, HeaderValue};

    #[test]
    fn untrusted_forwarded_headers_are_ignored() {
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", HeaderValue::from_static("203.0.113.9"));
        let peer = Some("127.0.0.1:1234".parse().unwrap());
        assert_eq!(
            client_ip(&headers, peer, false).as_deref(),
            Some("127.0.0.1")
        );
    }

    #[test]
    fn bearer_token_response_requires_explicit_opt_in() {
        let mut headers = HeaderMap::new();
        assert!(!return_session_token(&headers));
        headers.insert("x-forge-return-token", HeaderValue::from_static("true"));
        assert!(return_session_token(&headers));
        headers.insert("x-forge-return-token", HeaderValue::from_static("0"));
        assert!(!return_session_token(&headers));
    }

    #[test]
    fn trusted_forwarded_header_is_parsed_and_validated() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("203.0.113.9, 10.0.0.1"),
        );
        assert_eq!(
            client_ip(&headers, None, true).as_deref(),
            Some("203.0.113.9")
        );
        headers.insert("x-forwarded-for", HeaderValue::from_static("not-an-ip"));
        assert!(client_ip(&headers, None, true).is_none());
    }
}
