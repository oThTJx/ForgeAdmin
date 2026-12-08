//! Session middleware (ADR-020) as Tower/Axum middleware.

use crate::cookie::session_token_from_cookie_header;
use crate::gateway::{AuthGateway, SharedAuth};
use crate::session::SessionRecord;
use crate::user::UserAccount;
use axum::extract::Request;
use axum::response::{IntoResponse, Response};
use forge_kernel::core::Identity;
use forge_web_axum::WebError;
use futures_util::future::BoxFuture;
use std::convert::Infallible;
use std::task::{Context, Poll};
use tower::{Layer, Service};

/// Authenticated session attached by auth middleware.
#[derive(Debug, Clone)]
pub struct AuthSession {
    pub session: SessionRecord,
    pub user: UserAccount,
    pub identity: Identity,
}

/// Prefer `Authorization: Bearer`, fall back to `forge_session` cookie.
pub fn session_credential_from_headers(headers: &http::HeaderMap) -> Option<String> {
    if let Some(header) = headers
        .get(http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        let header = header.trim();
        if let Some(token) = header
            .strip_prefix("Bearer ")
            .or_else(|| header.strip_prefix("bearer "))
        {
            let token = token.trim();
            if !token.is_empty() {
                return Some(token.to_string());
            }
        }
    }
    headers
        .get(http::header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(session_token_from_cookie_header)
}

/// Tower layer: require a valid session (401 when missing/invalid).
#[derive(Clone)]
pub struct AuthSessionRequiredLayer {
    auth: SharedAuth,
}

impl AuthSessionRequiredLayer {
    pub fn new(auth: SharedAuth) -> Self {
        Self { auth }
    }
}

impl<S> Layer<S> for AuthSessionRequiredLayer {
    type Service = AuthSessionRequiredService<S>;

    fn layer(&self, inner: S) -> Self::Service {
        AuthSessionRequiredService {
            inner,
            auth: self.auth.clone(),
        }
    }
}

/// Tower layer: attach session when valid; continue otherwise.
#[derive(Clone)]
pub struct AuthSessionOptionalLayer {
    auth: SharedAuth,
}

impl AuthSessionOptionalLayer {
    pub fn new(auth: SharedAuth) -> Self {
        Self { auth }
    }
}

impl<S> Layer<S> for AuthSessionOptionalLayer {
    type Service = AuthSessionOptionalService<S>;

    fn layer(&self, inner: S) -> Self::Service {
        AuthSessionOptionalService {
            inner,
            auth: self.auth.clone(),
        }
    }
}

#[derive(Clone)]
pub struct AuthSessionRequiredService<S> {
    inner: S,
    auth: SharedAuth,
}

impl<S> Service<Request> for AuthSessionRequiredService<S>
where
    S: Service<Request, Error = Infallible> + Clone + Send + 'static,
    S::Response: IntoResponse,
    S::Future: Send + 'static,
{
    type Response = Response;
    type Error = Infallible;
    type Future = BoxFuture<'static, Result<Self::Response, Self::Error>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, mut req: Request) -> Self::Future {
        let auth = self.auth.clone();
        let mut inner = self.inner.clone();
        let token = session_credential_from_headers(req.headers());
        Box::pin(async move {
            match authenticate(auth.as_ref(), token).await {
                Ok(session) => {
                    req.extensions_mut().insert(session);
                    Ok(inner.call(req).await.expect("infallible").into_response())
                }
                Err(err) => Ok(err.into_response()),
            }
        })
    }
}

#[derive(Clone)]
pub struct AuthSessionOptionalService<S> {
    inner: S,
    auth: SharedAuth,
}

impl<S> Service<Request> for AuthSessionOptionalService<S>
where
    S: Service<Request, Error = Infallible> + Clone + Send + 'static,
    S::Response: IntoResponse,
    S::Future: Send + 'static,
{
    type Response = Response;
    type Error = Infallible;
    type Future = BoxFuture<'static, Result<Self::Response, Self::Error>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, mut req: Request) -> Self::Future {
        let auth = self.auth.clone();
        let mut inner = self.inner.clone();
        let token = session_credential_from_headers(req.headers());
        Box::pin(async move {
            if let Ok(session) = authenticate(auth.as_ref(), token).await {
                req.extensions_mut().insert(session);
            }
            Ok(inner.call(req).await.expect("infallible").into_response())
        })
    }
}

/// Convenience wrappers kept for call-site clarity (same as layer constructors).
pub fn auth_session_required(auth: SharedAuth) -> AuthSessionRequiredLayer {
    AuthSessionRequiredLayer::new(auth)
}

pub fn auth_session_optional(auth: SharedAuth) -> AuthSessionOptionalLayer {
    AuthSessionOptionalLayer::new(auth)
}

async fn authenticate(
    auth: &dyn AuthGateway,
    token: Option<String>,
) -> Result<AuthSession, WebError> {
    let token = token.ok_or_else(|| WebError::Unauthorized("missing session".into()))?;
    let (session, user, identity) = auth.authenticate(&token).await.map_err(WebError::from)?;
    Ok(AuthSession {
        session,
        user,
        identity,
    })
}
