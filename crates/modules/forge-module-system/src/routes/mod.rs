//! System HTTP routes assembled by the host into the protected admin router.
//!
//! Handlers live in domain submodules; this module owns shared aliases/helpers
//! and the public/protected router assembly.

use crate::captcha::CaptchaSettings;
use crate::catalog::{CatalogStore, UserProfileExtra};
use axum::routing::{delete, get, post, put};
use axum::Router;
use forge_auth::{
    CurrentUser, PasswordHasher, SessionStore, UserAccount, UserDirectory, UserStatus,
};
use forge_kernel::core::{permissions_grant, SessionInvalidation};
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

mod api_keys;
mod auth;
mod mfa;
mod monitor;
mod security;
mod state;
mod system;
mod tenants;
mod users;

pub use mfa::{SharedTotpVerifier, SharedWebAuthn};
pub use state::{
    PeerAddr, SecureSessionCookie, SharedAdminRuntime, SharedPermissionCodes, SharedPublisher,
    SystemState, TrustForwarded,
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

pub(super) fn require_any_perm(user: &CurrentUser, codes: &[&str]) -> Result<(), WebError> {
    let allowed = codes
        .iter()
        .any(|code| permissions_grant(user.user.permissions.iter().map(String::as_str), code))
        || permissions_grant(user.user.permissions.iter().map(String::as_str), "*");
    if allowed {
        Ok(())
    } else {
        Err(WebError::Forbidden("missing permission".into()))
    }
}

pub(super) fn public_user(u: &UserAccount, extra: &UserProfileExtra) -> Value {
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
        "role_ids": extra.role_ids,
        "dept_id": extra.dept_id,
    })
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
        .route(Method::POST, "/auth/mfa/webauthn/assert/finish");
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
        .with_state(state);
    PublicRouterContribution::new(router, catalog)
}

/// Route metadata for protected system routes (also used by contract tests).
pub fn protected_route_catalog() -> RouteCatalog {
    RouteCatalog::new()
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
        .route(Method::GET, "/admin/tenants")
        .route(Method::POST, "/admin/tenants")
        .route(Method::PUT, "/admin/tenants/{id}")
        .route(Method::DELETE, "/admin/tenants/{id}")
        .route(Method::GET, "/admin/users")
        .route(Method::POST, "/admin/users")
        .route(Method::PUT, "/admin/users/{id}")
        .route(Method::DELETE, "/admin/users/{id}")
        .route(Method::POST, "/admin/users/{id}/reset-password")
        .route(Method::GET, "/admin/roles")
        .route(Method::POST, "/admin/roles")
        .route(Method::PUT, "/admin/roles/{id}")
        .route(Method::DELETE, "/admin/roles/{id}")
        .route(Method::GET, "/admin/permission-codes")
        .route(Method::GET, "/admin/permission-tree")
        .route(Method::GET, "/admin/menus")
        .route(Method::POST, "/admin/menus")
        .route(Method::PUT, "/admin/menus/{id}")
        .route(Method::DELETE, "/admin/menus/{id}")
        .route(Method::PUT, "/admin/menus/reorder")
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
        .route(Method::GET, "/admin/params")
        .route(Method::POST, "/admin/params")
        .route(Method::PUT, "/admin/params/{id}")
        .route(Method::DELETE, "/admin/params/{id}")
        .route(Method::GET, "/admin/login-logs")
        .route(Method::GET, "/admin/sessions")
        .route(Method::DELETE, "/admin/sessions/{id}")
}

/// Protected system routes (state already applied).
///
/// Admin CRUD meta/audit/saved-views are mounted by the host with `SharedAdmin`.
pub fn protected_routes(state: SystemState) -> RouterContribution {
    let catalog = protected_route_catalog();

    let router = Router::new()
        .route("/auth/me", get(auth::me))
        .route("/auth/logout", post(auth::logout))
        .route("/auth/change-password", post(auth::change_password))
        .route("/auth/reauth", post(auth::reauth))
        .route("/auth/locale", post(auth::set_locale))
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
            "/admin/tenants",
            get(tenants::list_tenants).post(tenants::create_tenant),
        )
        .route(
            "/admin/tenants/{id}",
            put(tenants::update_tenant).delete(tenants::delete_tenant),
        )
        .route(
            "/admin/users",
            get(users::list_users).post(users::create_user),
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
        .route(
            "/admin/params",
            get(system::list_params).post(system::save_param),
        )
        .route(
            "/admin/params/{id}",
            put(system::save_param_put).delete(system::delete_param),
        )
        .route("/admin/login-logs", get(monitor::list_login_logs))
        .route("/admin/sessions", get(monitor::list_sessions))
        .route("/admin/sessions/{id}", delete(monitor::kick_session))
        .with_state(state);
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
