use crate::gateway::{shared_auth, SharedAuth};
use crate::middleware::{session_credential_from_headers, AuthSession};
use crate::session::MemorySessionStore;
use crate::user::{MemoryUserDirectory, UserAccount};
use crate::AuthService;
use forge_kernel::core::Identity;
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
            session_id: attached.session.session_id,
            user: attached.user,
            identity: attached.identity,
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
