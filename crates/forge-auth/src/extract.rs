use crate::gateway::{shared_auth, AuthGateway, SharedAuth};
use crate::middleware::AuthSession;
use crate::session::MemorySessionStore;
use crate::user::{MemoryUserDirectory, UserAccount};
use crate::AuthService;
use forge_core::Identity;
use forge_web::{FromRequestParts, Inject, RequestEnv, WebError, WebResult};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

/// Raw bearer token from `Authorization: Bearer …`.
#[derive(Debug, Clone)]
pub struct BearerToken(pub String);

impl FromRequestParts for BearerToken {
    fn from_parts<'a>(
        env: &'a RequestEnv,
    ) -> Pin<Box<dyn Future<Output = WebResult<Self>> + Send + 'a>> {
        Box::pin(async move {
            let header = env
                .parts
                .headers
                .get(http::header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| WebError::Unauthorized("missing Authorization".into()))?;
            let token = header
                .strip_prefix("Bearer ")
                .ok_or_else(|| WebError::Unauthorized("expected Bearer token".into()))?
                .trim();
            if token.is_empty() {
                return Err(WebError::Unauthorized("empty token".into()));
            }
            Ok(BearerToken(token.to_string()))
        })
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
