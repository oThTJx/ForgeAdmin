//! Session middleware (ADR-020) as Tower/Axum middleware.

use crate::cookie::session_token_from_cookie_header;
use crate::gateway::{AuthGateway, SharedAuth};
use crate::session::{SessionRecord, SessionScope, TenantBinding};
use crate::user::UserAccount;
use axum::extract::Request;
use axum::response::{IntoResponse, Response};
use forge_kernel::core::{
    with_tenant, with_tenant_product, Identity, TenantContext, TenantId, TenantProductScope,
    TENANT_ATTR, TENANT_CONTEXT_ATTR, TENANT_PRODUCT_ATTR,
};
use forge_web_axum::WebError;
use futures_util::future::BoxFuture;
use std::convert::Infallible;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use tower::{Layer, Service};

/// Control-plane writes require an MFA-satisfied session when the deployment
/// enforces platform-administrator MFA (`FORGE_ADMIN_REQUIRE_MFA`).
pub fn control_write_denied_by_mfa(
    required: bool,
    is_super_admin: bool,
    scope: SessionScope,
    method: &http::Method,
    mfa_verified: bool,
) -> bool {
    required
        && is_super_admin
        && matches!(scope, SessionScope::Control)
        && !mfa_verified
        && !matches!(
            *method,
            http::Method::GET | http::Method::HEAD | http::Method::OPTIONS
        )
}

pub type EffectivePermissionsFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Vec<String>, String>> + Send + 'a>>;

/// Computes the request-scoped effective permission codes for a session.
/// Implemented by the host over the menu/product catalogs; never persisted.
pub trait EffectivePermissionsResolver: Send + Sync {
    fn resolve<'a>(
        &'a self,
        session: &'a SessionRecord,
        user: &'a UserAccount,
    ) -> EffectivePermissionsFuture<'a>;
}

/// Request extension carrying shell ∩ grants effective permission codes.
#[derive(Debug, Clone)]
pub struct EffectivePermissions(pub Vec<String>);

/// An API-key session already carries the key's snapshot. Resolution may add
/// delegation-derived grants, so cap it by that snapshot instead of skipping
/// resolution; the key can only shrink, never widen.
/// Impersonation grants are enforced here, not only in the audit trail: an
/// expired grant and a write under a read-only grant are both refused.
fn impersonation_denied_at(
    grant: Option<&crate::impersonation::ImpersonationGrant>,
    method: &http::Method,
    now_unix: u64,
) -> Option<&'static str> {
    let grant = grant?;
    if grant.is_expired(now_unix) {
        return Some("impersonation_expired");
    }
    let is_read = matches!(method.as_str(), "GET" | "HEAD" | "OPTIONS");
    if !is_read && !grant.allows_write() {
        return Some("impersonation_read_only");
    }
    None
}

/// Apply [`impersonation_denied_at`] to a live session.
pub fn impersonation_denied(session: &AuthSession, method: &http::Method) -> Option<&'static str> {
    impersonation_denied_at(
        session.session.impersonation.as_ref(),
        method,
        crate::unix_now(),
    )
}

fn cap_api_key_permissions(session: &crate::session::SessionRecord, perms: &mut Vec<String>) {
    if session.session_id.starts_with("apikey:") {
        perms.retain(|perm| session.permissions.iter().any(|own| own == perm));
    }
}

/// Authenticated session attached by auth middleware.
#[derive(Debug, Clone)]
pub struct AuthSession {
    pub session: SessionRecord,
    pub user: UserAccount,
    pub identity: Identity,
}

#[cfg(test)]
mod mfa_gate_tests {
    use super::*;

    #[test]
    fn unverified_admin_control_write_is_denied() {
        assert!(control_write_denied_by_mfa(
            true,
            true,
            SessionScope::Control,
            &http::Method::POST,
            false
        ));
    }

    #[test]
    fn verified_read_tenant_or_optional_requests_pass() {
        for (required, admin, scope, method, verified) in [
            (true, true, SessionScope::Control, http::Method::POST, true),
            (true, true, SessionScope::Control, http::Method::GET, false),
            (
                true,
                true,
                SessionScope::TenantBase,
                http::Method::POST,
                false,
            ),
            (
                false,
                true,
                SessionScope::Control,
                http::Method::POST,
                false,
            ),
            (
                true,
                false,
                SessionScope::Control,
                http::Method::POST,
                false,
            ),
        ] {
            assert!(
                !control_write_denied_by_mfa(required, admin, scope, &method, verified),
                "required={required} admin={admin} verified={verified}"
            );
        }
    }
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
    resolver: Option<Arc<dyn EffectivePermissionsResolver>>,
    require_admin_mfa: bool,
}

impl AuthSessionRequiredLayer {
    pub fn new(auth: SharedAuth) -> Self {
        Self {
            auth,
            resolver: None,
            require_admin_mfa: false,
        }
    }

    pub fn with_resolver(mut self, resolver: Arc<dyn EffectivePermissionsResolver>) -> Self {
        self.resolver = Some(resolver);
        self
    }

    /// Deny control-plane writes for platform administrators whose session has
    /// not satisfied MFA (deployment opt-in, `FORGE_ADMIN_REQUIRE_MFA`).
    pub fn with_admin_mfa_requirement(mut self, required: bool) -> Self {
        self.require_admin_mfa = required;
        self
    }
}

impl<S> Layer<S> for AuthSessionRequiredLayer {
    type Service = AuthSessionRequiredService<S>;

    fn layer(&self, inner: S) -> Self::Service {
        AuthSessionRequiredService {
            inner,
            auth: self.auth.clone(),
            resolver: self.resolver.clone(),
            require_admin_mfa: self.require_admin_mfa,
        }
    }
}

/// Tower layer: attach session when valid; continue otherwise.
#[derive(Clone)]
pub struct AuthSessionOptionalLayer {
    auth: SharedAuth,
    resolver: Option<Arc<dyn EffectivePermissionsResolver>>,
}

impl AuthSessionOptionalLayer {
    pub fn new(auth: SharedAuth) -> Self {
        Self {
            auth,
            resolver: None,
        }
    }

    pub fn with_resolver(mut self, resolver: Arc<dyn EffectivePermissionsResolver>) -> Self {
        self.resolver = Some(resolver);
        self
    }
}

impl<S> Layer<S> for AuthSessionOptionalLayer {
    type Service = AuthSessionOptionalService<S>;

    fn layer(&self, inner: S) -> Self::Service {
        AuthSessionOptionalService {
            inner,
            auth: self.auth.clone(),
            resolver: self.resolver.clone(),
        }
    }
}

#[derive(Clone)]
pub struct AuthSessionRequiredService<S> {
    inner: S,
    auth: SharedAuth,
    resolver: Option<Arc<dyn EffectivePermissionsResolver>>,
    require_admin_mfa: bool,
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
        let resolver = self.resolver.clone();
        let require_admin_mfa = self.require_admin_mfa;
        let mut inner = self.inner.clone();
        let token = session_credential_from_headers(req.headers());
        Box::pin(async move {
            match authenticate(auth.as_ref(), token).await {
                Ok(mut session) => {
                    apply_session_tenant_binding(&mut session);
                    if control_write_denied_by_mfa(
                        require_admin_mfa,
                        session.user.is_super_admin,
                        session.session.scope,
                        req.method(),
                        session.session.mfa_verified,
                    ) {
                        return Ok(WebError::Forbidden("admin_mfa_required".into()).into_response());
                    }
                    if let Some(code) = impersonation_denied(&session, req.method()) {
                        return Ok(WebError::Forbidden(code.into()).into_response());
                    }
                    if let Some(resolver) = resolver {
                        match resolver.resolve(&session.session, &session.user).await {
                            Ok(mut perms) => {
                                cap_api_key_permissions(&session.session, &mut perms);
                                req.extensions_mut().insert(EffectivePermissions(perms));
                            }
                            Err(_error) => {
                                return Ok(WebError::Internal(
                                    "effective permissions unavailable".into(),
                                )
                                .into_response());
                            }
                        }
                    }
                    let context = session_tenant_context(&session.session.tenant);
                    let product_scope = session_product_scope(&session);
                    req.extensions_mut().insert(session);
                    let response = with_tenant(context, async move {
                        match product_scope {
                            Some(scope) => with_tenant_product(scope, inner.call(req))
                                .await
                                .expect("infallible"),
                            None => inner.call(req).await.expect("infallible"),
                        }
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
    resolver: Option<Arc<dyn EffectivePermissionsResolver>>,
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
        let resolver = self.resolver.clone();
        let mut inner = self.inner.clone();
        let token = session_credential_from_headers(req.headers());
        Box::pin(async move {
            if let Ok(mut session) = authenticate(auth.as_ref(), token).await {
                apply_session_tenant_binding(&mut session);
                if let Some(code) = impersonation_denied(&session, req.method()) {
                    return Ok(WebError::Forbidden(code.into()).into_response());
                }
                if let Some(resolver) = resolver {
                    if let Ok(mut perms) = resolver.resolve(&session.session, &session.user).await {
                        cap_api_key_permissions(&session.session, &mut perms);
                        req.extensions_mut().insert(EffectivePermissions(perms));
                    }
                }
                let context = session_tenant_context(&session.session.tenant);
                let product_scope = session_product_scope(&session);
                req.extensions_mut().insert(session);
                let response = with_tenant(context, async move {
                    match product_scope {
                        Some(scope) => with_tenant_product(scope, inner.call(req))
                            .await
                            .expect("infallible"),
                        None => inner.call(req).await.expect("infallible"),
                    }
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

fn session_product_scope(session: &AuthSession) -> Option<TenantProductScope> {
    if session.session.scope != crate::session::SessionScope::Product {
        return None;
    }
    let TenantBinding::Tenant { tenant_id } = &session.session.tenant else {
        return None;
    };
    let tenant = TenantId::new(tenant_id.clone()).ok()?;
    let product_id = session.session.tenant_product_id.as_deref()?;
    TenantProductScope::new(tenant, product_id).ok()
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
    session.user.attrs.remove(TENANT_PRODUCT_ATTR);
    session.identity.attrs.remove(TENANT_PRODUCT_ATTR);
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
            if let Some(product_id) = session
                .session
                .tenant_product_id
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                session.user.attrs.insert(TENANT_PRODUCT_ATTR, product_id);
                session
                    .identity
                    .attrs
                    .insert(TENANT_PRODUCT_ATTR, product_id);
            }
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

#[cfg(test)]
mod impersonation_middleware_tests {
    use super::impersonation_denied_at;
    use crate::impersonation::ImpersonationGrant;

    fn grant(read_only: bool) -> ImpersonationGrant {
        ImpersonationGrant::new(
            "actor",
            "acme",
            None,
            "support ticket",
            "T-1",
            read_only,
            1_000,
            60,
        )
        .expect("grant")
    }

    #[test]
    fn read_only_grants_allow_reads_and_deny_writes() {
        let grant = Some(grant(true));
        assert_eq!(
            impersonation_denied_at(grant.as_ref(), &http::Method::GET, 1_010),
            None
        );
        assert_eq!(
            impersonation_denied_at(grant.as_ref(), &http::Method::HEAD, 1_010),
            None
        );
        assert_eq!(
            impersonation_denied_at(grant.as_ref(), &http::Method::POST, 1_010),
            Some("impersonation_read_only")
        );
        assert_eq!(
            impersonation_denied_at(grant.as_ref(), &http::Method::DELETE, 1_010),
            Some("impersonation_read_only")
        );
    }

    #[test]
    fn writable_grants_allow_writes_until_they_expire() {
        let grant = Some(grant(false));
        assert_eq!(
            impersonation_denied_at(grant.as_ref(), &http::Method::PUT, 1_059),
            None
        );
        assert_eq!(
            impersonation_denied_at(grant.as_ref(), &http::Method::PUT, 1_060),
            Some("impersonation_expired")
        );
        assert_eq!(
            impersonation_denied_at(grant.as_ref(), &http::Method::GET, 1_060),
            Some("impersonation_expired")
        );
    }

    #[test]
    fn sessions_without_a_grant_are_unaffected() {
        assert_eq!(
            impersonation_denied_at(None, &http::Method::POST, 1_010),
            None
        );
    }
}
