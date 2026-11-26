use crate::service::AuthService;
use crate::session::MemorySessionStore;
use crate::user::{MemoryUserDirectory, UserAccount};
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

/// Authenticated principal — runs authoritative AuthService checks.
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
            let BearerToken(token) = BearerToken::from_parts(env).await?;
            let Inject(auth) = Inject::<DefaultAuthService>::from_parts(env).await?;
            let (session, user, identity) = auth.authenticate(&token).map_err(WebError::from)?;
            Ok(CurrentUser {
                session_id: session.session_id,
                user,
                identity,
            })
        })
    }
}

pub type DefaultAuthService = AuthService<MemoryUserDirectory, MemorySessionStore>;

pub fn memory_auth() -> (Arc<MemoryUserDirectory>, Arc<MemorySessionStore>, DefaultAuthService) {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let auth = AuthService::new(users.clone(), sessions.clone());
    (users, sessions, auth)
}
