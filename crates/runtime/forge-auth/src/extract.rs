use crate::gateway::{shared_auth, AuthGateway, SharedAuth};
use crate::middleware::{session_credential, session_credential_from_headers, AuthSession};
use crate::session::MemorySessionStore;
use crate::user::{MemoryUserDirectory, UserAccount};
use crate::AuthService;
use forge_kernel::core::Identity;
use forge_web::{FromRequestParts, Inject, RequestEnv, WebError, WebResult};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

/// Raw session token from `Authorization: Bearer …` or `forge_session` cookie.
#[derive(Debug, Clone)]
pub struct BearerToken(pub String);

impl FromRequestParts for BearerToken {
    fn from_parts<'a>(
        env: &'a RequestEnv,
    ) -> Pin<Box<dyn Future<Output = WebResult<Self>> + Send + 'a>> {
        Box::pin(async move {
            let token = session_credential(env)
                .ok_or_else(|| WebError::Unauthorized("missing session".into()))?;
            Ok(BearerToken(token))
        })
    }
}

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

/// Authenticated principal — runs authoritative checks via [`SharedAuth`].
#[derive(Debug, Clone)]
pub struct CurrentUser {
    pub session_id: String,
    pub user: UserAccount,
    pub identity: Identity,
}

impl FromRequestParts for CurrentUser {
    fn from_parts<'a>(
        env: &'a RequestEnv,
    ) -> Pin<Box<dyn Future<Output = WebResult<Self>> + Send + 'a>> {
        Box::pin(async move {
            // Prefer session attached by AuthSessionMiddleware (ADR-020).
            if let Some(attached) = env.extensions.get::<AuthSession>() {
                return Ok(CurrentUser {
                    session_id: attached.session.session_id.clone(),
                    user: attached.user.clone(),
                    identity: attached.identity.clone(),
                });
            }
            let BearerToken(token) = BearerToken::from_parts(env).await?;
            let Inject(auth) = Inject::<dyn AuthGateway>::from_parts(env).await?;
            let (session, user, identity) =
                auth.authenticate(&token).await.map_err(WebError::from)?;
            Ok(CurrentUser {
                session_id: session.session_id,
                user,
                identity,
            })
        })
    }
}

impl<S> axum::extract::FromRequestParts<S> for CurrentUser
where
    S: Send + Sync,
{
    type Rejection = WebError;

    async fn from_request_parts(
        parts: &mut http::request::Parts,
        state: &S,
    ) -> Result<Self, Self::Rejection> {
        let attached = parts
            .extensions
            .get::<AuthSession>()
            .cloned()
            .ok_or_else(|| WebError::Unauthorized("missing authenticated session".into()))?;
        let _ = state;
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
