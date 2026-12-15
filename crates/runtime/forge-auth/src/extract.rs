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
        Ok(CurrentUser {
            session_id: attached.session.session_id.clone(),
            user: attached.user,
            identity: attached.identity,
            tenant: attached.session.tenant,
            app_key: attached.session.app_key,
        })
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
            
                is_platform_admin: false,},
            identity: Identity::default(),
        
            tenant: crate::session::TenantBinding::single_default(),
            app_key: None,
        }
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
