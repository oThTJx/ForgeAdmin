//! System HTTP routes assembled by the host into the protected admin router.
//!
//! Handlers live in domain submodules; this module owns shared aliases/helpers
//! and the public/protected router assembly.

use crate::captcha::CaptchaSettings;
use crate::catalog::{CatalogStore, UserProfileExtra};
use forge_admin_runtime::{mount_admin_meta, mount_audit_log, mount_saved_views, PermissionPolicy};
use forge_auth::{
    CurrentUser, PasswordHasher, SessionStore, UserAccount, UserDirectory, UserStatus,
};
use forge_kernel::core::{permissions_grant, SessionInvalidation};
use forge_web::{HandlerFn, HandlerFnBody, Router, WebError};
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
mod system;
mod users;

pub use mfa::{SharedTotpVerifier, SharedWebAuthn};

pub(super) const LIST_PAGE: u64 = 20;

pub(super) fn page_rows(rows: Vec<Value>, params: &BTreeMap<String, String>) -> (Vec<Value>, u64) {
    crate::paging::page_values(rows, &crate::paging::parse(params, LIST_PAGE))
}

pub(super) fn page_records<T: serde::Serialize>(
    items: Vec<T>,
    params: &BTreeMap<String, String>,
) -> (Vec<Value>, u64) {
    page_rows(crate::paging::serialize_all(items), params)
}

pub(super) fn require_perm(user: &CurrentUser, code: &str) -> Result<(), WebError> {
    if permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), code)
        || permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), "*")
    {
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
        "attrs": u.attrs.iter().map(|(k,v)| (k.to_string(), v.to_string())).collect::<BTreeMap<_,_>>(),
        "allowed_entries": u.allowed_entries,
        "locale": u.locale,
        "role_ids": extra.role_ids,
        "dept_id": extra.dept_id,
    })
}

/// Public auth routes (contributed via [`super::SystemModule`]; not a host free-function API).
pub(super) fn public_routes() -> Router {
    Router::new()
        .get("/auth/login-config", HandlerFn::new(auth::login_config))
        .get("/auth/captcha", HandlerFn::new(auth::captcha))
        .post(
            "/auth/captcha/verify",
            HandlerFnBody::new(auth::captcha_verify),
        )
        .post("/auth/login", HandlerFnBody::new(auth::login))
        .post(
            "/auth/mfa/challenge",
            HandlerFnBody::new(mfa::mfa_challenge),
        )
        .post(
            "/auth/mfa/webauthn/assert/begin",
            HandlerFnBody::new(mfa::webauthn_assert_begin),
        )
        .post(
            "/auth/mfa/webauthn/assert/finish",
            HandlerFnBody::new(mfa::webauthn_assert_finish),
        )
}

pub(super) fn protected_routes() -> Router {
    Router::new()
        .get("/auth/me", HandlerFn::new(auth::me))
        .post("/auth/logout", HandlerFn::new(auth::logout))
        .post(
            "/auth/change-password",
            HandlerFnBody::new(auth::change_password),
        )
        .post("/auth/reauth", HandlerFnBody::new(auth::reauth))
        .post("/auth/locale", HandlerFnBody::new(auth::set_locale))
        .get("/auth/mfa/status", HandlerFn::new(mfa::mfa_status))
        .post("/auth/mfa/totp/enroll", HandlerFn::new(mfa::totp_enroll))
        .post(
            "/auth/mfa/totp/confirm",
            HandlerFnBody::new(mfa::totp_confirm),
        )
        .post(
            "/auth/mfa/totp/disable",
            HandlerFnBody::new(mfa::totp_disable),
        )
        .post(
            "/auth/mfa/webauthn/register/begin",
            HandlerFn::new(mfa::webauthn_register_begin),
        )
        .post(
            "/auth/mfa/webauthn/register/finish",
            HandlerFnBody::new(mfa::webauthn_register_finish),
        )
        .post(
            "/auth/mfa/webauthn/register/soft",
            HandlerFn::new(mfa::webauthn_register_soft),
        )
        .delete(
            "/auth/mfa/webauthn/{id}",
            HandlerFn::new(mfa::webauthn_revoke),
        )
        .get(
            "/admin/security/api-keys",
            HandlerFn::new(api_keys::list_keys),
        )
        .post(
            "/admin/security/api-keys",
            HandlerFnBody::new(api_keys::issue_key),
        )
        .delete(
            "/admin/security/api-keys/{id}",
            HandlerFn::new(api_keys::revoke_key),
        )
        .get(
            "/admin/access",
            HandlerFn::new(monitor::access_check_handler),
        )
        .get("/admin/menus/tree", HandlerFn::new(system::menus_tree))
        .get("/admin/dashboard", HandlerFn::new(monitor::dashboard))
        .get(
            "/admin/system/monitor",
            HandlerFn::new(monitor::system_monitor),
        )
        .get(
            "/admin/security/status",
            HandlerFn::new(security::security_status),
        )
        .get("/admin/users", HandlerFn::new(users::list_users))
        .post("/admin/users", HandlerFnBody::new(users::create_user))
        .put("/admin/users/{id}", HandlerFnBody::new(users::update_user))
        .delete("/admin/users/{id}", HandlerFn::new(users::delete_user))
        .post(
            "/admin/users/{id}/reset-password",
            HandlerFnBody::new(users::reset_password),
        )
        .get("/admin/roles", HandlerFn::new(system::list_roles))
        .post("/admin/roles", HandlerFnBody::new(system::save_role))
        .put(
            "/admin/roles/{id}",
            HandlerFnBody::new(system::save_role_put),
        )
        .delete("/admin/roles/{id}", HandlerFn::new(system::delete_role))
        .get(
            "/admin/permission-codes",
            HandlerFn::new(system::list_permission_codes),
        )
        .get("/admin/menus", HandlerFn::new(system::list_menus_admin))
        .post("/admin/menus", HandlerFnBody::new(system::save_menu))
        .put(
            "/admin/menus/{id}",
            HandlerFnBody::new(system::save_menu_put),
        )
        .delete("/admin/menus/{id}", HandlerFn::new(system::delete_menu))
        .get("/admin/depts", HandlerFn::new(system::list_depts))
        .post("/admin/depts", HandlerFnBody::new(system::save_dept))
        .put(
            "/admin/depts/{id}",
            HandlerFnBody::new(system::save_dept_put),
        )
        .delete("/admin/depts/{id}", HandlerFn::new(system::delete_dept))
        .get("/admin/dict-types", HandlerFn::new(system::list_dict_types))
        .post(
            "/admin/dict-types",
            HandlerFnBody::new(system::save_dict_type),
        )
        .put(
            "/admin/dict-types/{id}",
            HandlerFnBody::new(system::save_dict_type_put),
        )
        .delete(
            "/admin/dict-types/{id}",
            HandlerFn::new(system::delete_dict_type),
        )
        .get("/admin/dict-items", HandlerFn::new(system::list_dict_items))
        .post(
            "/admin/dict-items",
            HandlerFnBody::new(system::save_dict_item),
        )
        .put(
            "/admin/dict-items/{id}",
            HandlerFnBody::new(system::save_dict_item_put),
        )
        .delete(
            "/admin/dict-items/{id}",
            HandlerFn::new(system::delete_dict_item),
        )
        .get("/admin/params", HandlerFn::new(system::list_params))
        .post("/admin/params", HandlerFnBody::new(system::save_param))
        .put(
            "/admin/params/{id}",
            HandlerFnBody::new(system::save_param_put),
        )
        .delete("/admin/params/{id}", HandlerFn::new(system::delete_param))
        .get(
            "/admin/login-logs",
            HandlerFn::new(monitor::list_login_logs),
        )
        .get("/admin/sessions", HandlerFn::new(monitor::list_sessions))
        .delete(
            "/admin/sessions/{id}",
            HandlerFn::new(monitor::kick_session),
        )
        .merge(mount_audit_log::<PermissionPolicy>())
        .merge(mount_admin_meta::<PermissionPolicy>())
        .merge(mount_saved_views::<PermissionPolicy>())
}
