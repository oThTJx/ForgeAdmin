//! Session middleware (ADR-020) as Tower/Axum middleware.

use crate::cookie::session_token_from_cookie_header;
use crate::gateway::{AuthGateway, SharedAuth};
use crate::session::{SessionRecord, TenantBinding};
use crate::user::UserAccount;
use axum::extract::Request;
use axum::response::{IntoResponse, Response};
use forge_kernel::core::{
    with_tenant, Identity, TenantContext, TenantId, TENANT_ATTR, TENANT_CONTEXT_ATTR,
};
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
        if let Some((scheme, token)) = header.trim().split_once(' ') {
            if scheme.eq_ignore_ascii_case("bearer") {
                let token = token.trim();
                if !token.is_empty() {
                    return Some(token.to_string());
                }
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
                Ok(mut session) => {
                    apply_session_tenant_binding(&mut session);
                    let context = session_tenant_context(&session.session.tenant);
                    req.extensions_mut().insert(session);
                    let response = with_tenant(context, async move {
                        inner.call(req).await.expect("infallible")
                    })
                    .await;
                    Ok(response.into_response())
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
            if let Ok(mut session) = authenticate(auth.as_ref(), token).await {
                apply_session_tenant_binding(&mut session);
                let context = session_tenant_context(&session.session.tenant);
                req.extensions_mut().insert(session);
                let response = with_tenant(context, async move {
                    inner.call(req).await.expect("infallible")
                })
                .await;
                return Ok(response.into_response());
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

fn session_tenant_context(binding: &TenantBinding) -> TenantContext {
    match binding {
        TenantBinding::Tenant { tenant_id } => TenantContext::Tenant(
            TenantId::new(tenant_id.clone()).expect("session tenant validated on write"),
        ),
        TenantBinding::Global => TenantContext::Global,
    }
}

/// Stamp trusted tenant attrs from the session `TenantBinding` (ADR-031).
///
/// Request headers are not an authority. `Tenant` binding sets both
/// `TENANT_ATTR` and `TENANT_CONTEXT_ATTR`; `Global` clears them (platform All).
fn apply_session_tenant_binding(session: &mut AuthSession) {
    session.user.attrs.remove(TENANT_CONTEXT_ATTR);
    session.identity.attrs.remove(TENANT_CONTEXT_ATTR);
    match &session.session.tenant {
        TenantBinding::Tenant { tenant_id } => {
            session.user.attrs.insert(TENANT_ATTR, tenant_id.as_str());
            session
                .identity
                .attrs
                .insert(TENANT_ATTR, tenant_id.as_str());
            session
                .user
                .attrs
                .insert(TENANT_CONTEXT_ATTR, tenant_id.as_str());
            session
                .identity
                .attrs
                .insert(TENANT_CONTEXT_ATTR, tenant_id.as_str());
        }
        TenantBinding::Global => {
            session.user.attrs.remove(TENANT_ATTR);
            session.identity.attrs.remove(TENANT_ATTR);
        }
    }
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
