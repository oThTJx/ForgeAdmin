//! Member-authenticated principal + Bearer-only middleware (ADR-029).

use crate::error::AuthError;
use axum::extract::Request;
use axum::response::{IntoResponse, Response};
use futures_util::future::BoxFuture;
use http::StatusCode;
use std::convert::Infallible;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use tower::{Layer, Service};

/// Authenticated C-end principal injected by [`member_session_required`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberPrincipal {
    pub member_id: String,
    /// Payment / ledger tenant for this member (from `forge_members.tenant_id`).
    pub tenant_id: String,
    /// Propagated for payment / verification bridges that reject test accounts.
    pub test_only: bool,
}

/// Resolve a member access token. Implementations **must not** fall back to cookies.
pub trait MemberSessionResolver: Send + Sync {
    fn resolve<'a>(
        &'a self,
        token: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<Option<MemberPrincipal>, AuthError>> + Send + 'a>>;
}

/// State for the member session middleware.
#[derive(Clone)]
pub struct MemberAuthState {
    pub resolver: Arc<dyn MemberSessionResolver>,
}

/// Read only `Authorization: Bearer …` (no cookie fallback).
pub fn bearer_token_from_headers(headers: &http::HeaderMap) -> Option<String> {
    let header = headers.get(http::header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = header.trim().split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = token.trim();
    (!token.is_empty()).then(|| token.to_string())
}

fn unauthorized_empty() -> Response {
    Response::builder()
        .status(StatusCode::UNAUTHORIZED)
        .body(axum::body::Body::empty())
        .unwrap_or_else(|_| StatusCode::UNAUTHORIZED.into_response())
}

/// Tower layer: require a valid member Bearer token; failures are always 401 with empty body.
#[derive(Clone)]
pub struct MemberSessionRequiredLayer {
    state: MemberAuthState,
}

impl MemberSessionRequiredLayer {
    pub fn new(state: MemberAuthState) -> Self {
        Self { state }
    }
}

impl<S> Layer<S> for MemberSessionRequiredLayer {
    type Service = MemberSessionRequiredService<S>;

    fn layer(&self, inner: S) -> Self::Service {
        MemberSessionRequiredService {
            inner,
            state: self.state.clone(),
        }
    }
}

#[derive(Clone)]
pub struct MemberSessionRequiredService<S> {
    inner: S,
    state: MemberAuthState,
}

impl<S> Service<Request> for MemberSessionRequiredService<S>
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
        let resolver = self.state.resolver.clone();
        let mut inner = self.inner.clone();
        let token = bearer_token_from_headers(req.headers());
        Box::pin(async move {
            let Some(token) = token else {
                return Ok(unauthorized_empty());
            };
            match resolver.resolve(&token).await {
                Ok(Some(principal)) => {
                    let context = match forge_kernel::core::TenantId::new(principal.tenant_id.clone())
                    {
                        Ok(tenant) => forge_kernel::core::TenantContext::Tenant(tenant),
                        Err(_) => return Ok(unauthorized_empty()),
                    };
                    req.extensions_mut().insert(principal);
                    let response = forge_kernel::core::with_tenant(context, async move {
                        inner.call(req).await.expect("infallible")
                    })
                    .await;
                    Ok(response.into_response())
                }
                Ok(None) | Err(_) => Ok(unauthorized_empty()),
            }
        })
    }
}

pub fn member_session_required(state: MemberAuthState) -> MemberSessionRequiredLayer {
    MemberSessionRequiredLayer::new(state)
}

impl<S> axum::extract::FromRequestParts<S> for MemberPrincipal
where
    S: Send + Sync,
{
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut http::request::Parts,
        _state: &S,
    ) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<MemberPrincipal>()
            .cloned()
            .ok_or_else(unauthorized_empty)
    }
}

#[cfg(test)]
mod bearer_token_tests {
    use super::bearer_token_from_headers;
    use http::{HeaderMap, HeaderValue};

    #[test]
    fn accepts_case_insensitive_and_extra_whitespace() {
        let mut headers = HeaderMap::new();
        headers.insert(
            http::header::AUTHORIZATION,
            HeaderValue::from_static("bEaReR   token-value"),
        );
        assert_eq!(
            bearer_token_from_headers(&headers).as_deref(),
            Some("token-value")
        );
    }

    #[test]
    fn rejects_other_schemes_and_empty_tokens() {
        let mut headers = HeaderMap::new();
        headers.insert(
            http::header::AUTHORIZATION,
            HeaderValue::from_static("Basic abc"),
        );
        assert!(bearer_token_from_headers(&headers).is_none());
        headers.insert(
            http::header::AUTHORIZATION,
            HeaderValue::from_static("Bearer   "),
        );
        assert!(bearer_token_from_headers(&headers).is_none());
    }
}
