use crate::gateway::{shared_auth, SharedAuth};
use crate::middleware::{session_credential_from_headers, AuthSession};
use crate::session::MemorySessionStore;
use crate::user::{MemoryUserDirectory, UserAccount};
use crate::AuthService;
use forge_kernel::core::{permissions_grant, Identity};
use forge_web_axum::WebError;
use std::sync::Arc;

/// Raw session token from `Authorization: Bearer …` or `forge_session` cookie.
#[derive(Debug, Clone)]
pub struct BearerToken(pub String);

impl<S> axum::extract::FromRequestParts<S> for BearerToken
where
    S: Send + Sync,
{
    type Rejection = WebError;

    async fn from_request_parts(
        parts: &mut http::request::Parts,
        _state: &S,
    ) -> Result<Self, Self::Rejection> {
        session_credential_from_headers(&parts.headers)
            .map(BearerToken)
            .ok_or_else(|| WebError::Unauthorized("missing session".into()))
    }
}

impl CurrentUser {
    /// Project the authenticated session into the handler-facing principal.
    pub fn from_auth_session(session: &AuthSession) -> Self {
        Self {
            session_id: session.session.session_id.clone(),
            user: session.user.clone(),
            identity: session.identity.clone(),
            tenant: session.session.tenant.clone(),
            app_key: session.session.app_key.clone(),
            product_id: session.session.product_id.clone(),
        }
    }
}

/// Authenticated principal — requires [`AuthSession`] in request extensions.
#[derive(Debug, Clone)]
pub struct CurrentUser {
    pub session_id: String,
    pub user: UserAccount,
    pub identity: Identity,
    /// Effective tenant binding for this session (ADR-031).
    pub tenant: crate::session::TenantBinding,
    /// Bound application key, if any.
    pub app_key: Option<String>,
    /// Bound product (session scope), if any.
    pub product_id: Option<String>,
}

/// Outcome of the Admin route application-scope gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppScopeDecision {
    Allow,
    SelectionRequired,
    Denied,
}

/// Decide whether a principal may call `path` given the bound app's allowlist.
///
/// Platform administrators waive the prefix check (ops console). Ordinary users
/// must be bound to an application whose shell allowlist covers `path`.
pub fn evaluate_app_scope(
    user: &CurrentUser,
    path: &str,
    allowed_prefixes: &[String],
) -> AppScopeDecision {
    if user.app_key.is_none() && user.product_id.is_none() {
        return AppScopeDecision::SelectionRequired;
    }
    let allowed = allowed_prefixes
        .iter()
        .any(|prefix| path == prefix || path.starts_with(&format!("{prefix}/")));
    if allowed {
        AppScopeDecision::Allow
    } else {
        AppScopeDecision::Denied
    }
}

/// True when the principal's permission set covers `code` (wildcards included).
pub fn has_permission(user: &CurrentUser, code: &str) -> bool {
    permissions_grant(user.user.permissions.iter().map(String::as_str), code)
}

/// Fail-closed guard for Admin handlers.
pub fn require_permission(user: &CurrentUser, code: &str) -> Result<(), WebError> {
    if has_permission(user, code) {
        Ok(())
    } else {
        Err(WebError::Forbidden("missing permission".into()))
    }
}

impl<S> axum::extract::FromRequestParts<S> for CurrentUser
where
    S: Send + Sync,
{
    type Rejection = WebError;

    async fn from_request_parts(
        parts: &mut http::request::Parts,
        _state: &S,
    ) -> Result<Self, Self::Rejection> {
        let attached = parts
            .extensions
            .get::<AuthSession>()
            .cloned()
            .ok_or_else(|| WebError::Unauthorized("missing authenticated session".into()))?;
        Ok(CurrentUser::from_auth_session(&attached))
    }
}

pub type DefaultAuthService = AuthService<MemoryUserDirectory, MemorySessionStore>;

pub fn memory_auth() -> (
    Arc<MemoryUserDirectory>,
    Arc<MemorySessionStore>,
    DefaultAuthService,
    SharedAuth,
) {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let auth = AuthService::new(users.clone(), sessions.clone());
    let shared = shared_auth(auth.clone());
    (users, sessions, auth, shared)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::user::UserStatus;
    use forge_kernel::core::AttrMap;

    fn principal(permissions: &[&str]) -> CurrentUser {
        CurrentUser {
            session_id: "s1".into(),
            user: UserAccount {
                id: "u1".into(),
                username: "admin".into(),
                password: String::new(),
                status: UserStatus::Active,
                permissions: permissions.iter().map(|p| (*p).to_string()).collect(),
                perm_version: 1,
                deleted: false,
                attrs: AttrMap::new(),
                allowed_entries: Vec::new(),
                locale: "en-US".into(),
                is_super_admin: false,
            },
            identity: Identity::default(),
            tenant: crate::session::TenantBinding::single_default(),
            app_key: None,
            product_id: None,
        }
    }

    fn user(bound: Option<&str>, admin: bool) -> CurrentUser {
        let mut u = principal(&[]);
        u.user.is_super_admin = admin;
        u.app_key = bound.map(str::to_string);
        u
    }

    #[test]
    fn platform_admin_still_needs_a_scope_binding() {
        assert_eq!(
            evaluate_app_scope(&user(None, true), "/admin/tenants", &[]),
            AppScopeDecision::SelectionRequired
        );
        let allowed = vec!["/admin/tenants".to_string()];
        assert_eq!(
            evaluate_app_scope(&user(Some("forge.app.platform"), true), "/admin/tenants", &allowed),
            AppScopeDecision::Allow
        );
    }

    #[test]
    fn product_scope_does_not_need_app_key() {
        let mut u = user(None, false);
        u.product_id = Some("commerce.suite".into());
        let allowed = vec!["/admin/cms".to_string()];
        assert_eq!(
            evaluate_app_scope(&u, "/admin/cms", &allowed),
            AppScopeDecision::Allow
        );
        assert_eq!(
            evaluate_app_scope(&u, "/admin/tenants", &allowed),
            AppScopeDecision::Denied
        );
    }

    #[test]
    fn unbound_requires_selection() {
        assert_eq!(
            evaluate_app_scope(&user(None, false), "/admin/users", &[]),
            AppScopeDecision::SelectionRequired
        );
    }

    #[test]
    fn bound_prefix_is_allowed() {
        let allowed = vec!["/admin/users".to_string()];
        assert_eq!(
            evaluate_app_scope(
                &user(Some("forge.app.mall"), false),
                "/admin/users/42",
                &allowed
            ),
            AppScopeDecision::Allow
        );
    }

    #[test]
    fn segment_boundary_is_respected() {
        let allowed = vec!["/admin/users".to_string()];
        assert_eq!(
            evaluate_app_scope(
                &user(Some("forge.app.mall"), false),
                "/admin/users-archive",
                &allowed
            ),
            AppScopeDecision::Denied
        );
    }

    #[test]
    fn missing_prefix_denied() {
        let allowed = vec!["/admin/users".to_string()];
        assert_eq!(
            evaluate_app_scope(
                &user(Some("forge.app.mall"), false),
                "/admin/tenants",
                &allowed
            ),
            AppScopeDecision::Denied
        );
    }

    #[test]
    fn require_permission_accepts_exact_prefix_and_wildcard() {
        assert!(require_permission(&principal(&["notes.access"]), "notes.access").is_ok());
        assert!(require_permission(&principal(&["notes.*"]), "notes.publish").is_ok());
        assert!(require_permission(&principal(&["*"]), "system.user.delete").is_ok());
    }

    #[test]
    fn require_permission_rejects_missing_code() {
        assert!(matches!(
            require_permission(&principal(&["notes.access"]), "notes.publish"),
            Err(WebError::Forbidden(_))
        ));
    }
}
