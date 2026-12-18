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

/// Explicit TenantProduct instance header for member/public business routes.
///
/// Carries the stable `tenant_product_id` (`{tenant}:{product}`). Tenant-level
/// member identity/inbox routes ignore it; product-scoped routes require it.
pub const TENANT_PRODUCT_HEADER: &str = "x-forge-tenant-product";

/// Read the explicit TenantProduct instance header (trimmed, non-empty).
pub fn tenant_product_from_headers(headers: &http::HeaderMap) -> Option<String> {
    let raw = headers.get(TENANT_PRODUCT_HEADER)?.to_str().ok()?;
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Resolve a stable `tenant_product_id` to an active TenantProduct instance.
pub trait TenantProductInstanceResolver: Send + Sync {
    fn resolve<'a>(
        &'a self,
        tenant_product_id: &'a str,
    ) -> Pin<
        Box<
            dyn Future<Output = Result<Option<forge_kernel::core::TenantProductScope>, AuthError>>
                + Send
                + 'a,
        >,
    >;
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
    /// Active TenantProduct instance validation for product-scoped member routes.
    pub tenant_products: Option<Arc<dyn TenantProductInstanceResolver>>,
}

/// Member routes that belong to the tenant identity/inbox domain and therefore
/// do not require a TenantProduct instance. Every other member route is product
/// data and fails closed without an explicit valid header.
fn member_route_is_tenant_level(path: &str) -> bool {
    path.starts_with("/member/auth/")
        || path == "/member/messages"
        || path.starts_with("/member/messages/")
        || path == "/member/messaging/preferences"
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

fn forbidden_empty() -> Response {
    Response::builder()
        .status(StatusCode::FORBIDDEN)
        .body(axum::body::Body::empty())
        .unwrap_or_else(|_| StatusCode::FORBIDDEN.into_response())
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
        let product_resolver = self.state.tenant_products.clone();
        let mut inner = self.inner.clone();
        let token = bearer_token_from_headers(req.headers());
        let requested_product = tenant_product_from_headers(req.headers());
        let path = req.uri().path().to_string();
        Box::pin(async move {
            let Some(token) = token else {
                return Ok(unauthorized_empty());
            };
            match resolver.resolve(&token).await {
                Ok(Some(principal)) => {
                    let context =
                        match forge_kernel::core::TenantId::new(principal.tenant_id.clone()) {
                            Ok(tenant) => forge_kernel::core::TenantContext::Tenant(tenant),
                            Err(_) => return Ok(unauthorized_empty()),
                        };
                    let product_required = !member_route_is_tenant_level(&path);
                    let product_scope = match requested_product {
                        Some(raw) => {
                            let Some(product_resolver) = product_resolver.as_ref() else {
                                return Ok(forbidden_empty());
                            };
                            match product_resolver.resolve(&raw).await {
                                Ok(Some(scope))
                                    if scope.tenant_id.as_str() == principal.tenant_id =>
                                {
                                    Some(scope)
                                }
                                _ => return Ok(forbidden_empty()),
                            }
                        }
                        None if product_required => return Ok(forbidden_empty()),
                        None => None,
                    };
                    req.extensions_mut().insert(principal);
                    let response = forge_kernel::core::with_tenant(context, async move {
                        match product_scope {
                            Some(scope) => {
                                forge_kernel::core::with_tenant_product(scope, inner.call(req))
                                    .await
                                    .expect("infallible")
                            }
                            None => inner.call(req).await.expect("infallible"),
                        }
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
