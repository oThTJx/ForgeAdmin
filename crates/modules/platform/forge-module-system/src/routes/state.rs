//! Typed request state for system HTTP handlers (ADR-025).

use super::{
    SharedCaptchas, SharedCatalog, SharedHasher, SharedInvalidation, SharedSessions,
    SharedTotpVerifier, SharedUsers, SharedWebAuthn,
};
use crate::app_catalog::SharedAppCatalog;
use crate::enterprise_auth::{
    SharedApiKeys, SharedMfaPending, SharedTotpStore, SharedWebAuthnCreds,
};
use crate::platform_invite::SharedPlatformInviteLedger;
use crate::tenant::SharedTenantScope;
use forge_admin_runtime::{AdminRuntime, PermissionPolicy, SharedAudit};
use forge_auth::SharedAuth;
use forge_module_messaging_api::MessagePublisher;
use forge_module_system_api::SharedLoginMfa;
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;

pub type SharedPublisher = Arc<dyn MessagePublisher>;
pub type SharedAdminRuntime = Arc<AdminRuntime<PermissionPolicy>>;
pub type SharedPermissionCodes = Arc<Vec<String>>;

/// Validates deployment-scoped file attachments referenced by a tenant create.
/// Implemented at host wiring over the storage module; the system module keeps
/// no direct dependency on storage.
pub trait TenantAttachmentValidator: Send + Sync {
    fn validate<'a>(
        &'a self,
        actor: &'a forge_auth::CurrentUser,
        file_ids: &'a [String],
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>>;
}

/// Default used when no storage module is mounted: non-empty attachments fail
/// closed.
#[allow(dead_code)]
pub struct DenyAttachments;

impl TenantAttachmentValidator for DenyAttachments {
    fn validate<'a>(
        &'a self,
        _actor: &'a forge_auth::CurrentUser,
        file_ids: &'a [String],
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
        Box::pin(async move {
            if file_ids.is_empty() {
                Ok(())
            } else {
                Err("attachment storage unavailable".into())
            }
        })
    }
}

pub type SharedTenantAttachments = Arc<dyn TenantAttachmentValidator>;
pub type SharedScimStore = Arc<dyn crate::scim::ScimStore>;

/// Closed state for system public + protected routers.
#[derive(Clone)]
pub struct SystemState {
    pub auth: SharedAuth,
    pub users: SharedUsers,
    pub sessions: SharedSessions,
    pub hasher: SharedHasher,
    pub catalog: SharedCatalog,
    pub captchas: SharedCaptchas,
    pub invalidation: SharedInvalidation,
    pub audit: SharedAudit,
    pub permission_codes: SharedPermissionCodes,
    pub publisher: SharedPublisher,
    pub admin: SharedAdminRuntime,
    pub login_mfa: SharedLoginMfa,
    pub totp: SharedTotpStore,
    pub totp_verifier: SharedTotpVerifier,
    pub mfa_pending: SharedMfaPending,
    pub webauthn: SharedWebAuthn,
    pub webauthn_creds: SharedWebAuthnCreds,
    pub api_keys: SharedApiKeys,
    pub tenant_scope: SharedTenantScope,
    /// Boot-derived application catalog (ADR-030): products, menus, shells.
    pub app_catalog: SharedAppCatalog,
    /// Pack includes + Admin route allowlists per application.
    pub shell_index: std::sync::Arc<crate::AppShellIndex>,
    /// Tenant-aware effective shell (product include overrides).
    pub shell_resolver: crate::SharedShellResolver,
    /// Declarative product catalog for tenant entitlement.
    pub products: crate::SharedProductRegistry,
    /// Platform invite tokens + activation outbox queue (Task 26 / 36).
    pub invites: SharedPlatformInviteLedger,
    pub tenant_attachments: SharedTenantAttachments,
    /// SCIM directory (W7-5b); in-memory or Postgres-backed.
    pub scim: SharedScimStore,
    /// OIDC provider runtime; `None` keeps `/auth/oidc/callback` closed.
    pub oidc: Option<std::sync::Arc<crate::oidc::OidcRuntime>>,
    /// SAML ACS runtime; `None` keeps `/auth/saml/callback` closed.
    pub saml: Option<std::sync::Arc<crate::saml::SamlRuntime>>,
    pub cookie_secure: bool,
    pub trust_forwarded: bool,
}

/// Typed `Secure` flag for the session cookie (never read from process env in handlers).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecureSessionCookie(pub bool);

/// Whether edge-forwarded client IP headers are authoritative.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrustForwarded(pub bool);

macro_rules! from_ref_field {
    ($field:ident, $ty:ty) => {
        impl axum::extract::FromRef<SystemState> for $ty {
            fn from_ref(state: &SystemState) -> Self {
                state.$field.clone()
            }
        }
    };
}

from_ref_field!(auth, SharedAuth);
from_ref_field!(users, SharedUsers);
from_ref_field!(sessions, SharedSessions);
from_ref_field!(hasher, SharedHasher);
from_ref_field!(catalog, SharedCatalog);
from_ref_field!(captchas, SharedCaptchas);
from_ref_field!(invalidation, SharedInvalidation);
from_ref_field!(audit, SharedAudit);
from_ref_field!(permission_codes, SharedPermissionCodes);
from_ref_field!(publisher, SharedPublisher);
from_ref_field!(admin, SharedAdminRuntime);
from_ref_field!(login_mfa, SharedLoginMfa);
from_ref_field!(totp, SharedTotpStore);
from_ref_field!(totp_verifier, SharedTotpVerifier);
from_ref_field!(mfa_pending, SharedMfaPending);
from_ref_field!(webauthn, SharedWebAuthn);
from_ref_field!(webauthn_creds, SharedWebAuthnCreds);
from_ref_field!(api_keys, SharedApiKeys);
from_ref_field!(tenant_scope, SharedTenantScope);
from_ref_field!(app_catalog, SharedAppCatalog);
from_ref_field!(shell_index, std::sync::Arc<crate::AppShellIndex>);
from_ref_field!(shell_resolver, crate::SharedShellResolver);
from_ref_field!(products, crate::SharedProductRegistry);
from_ref_field!(invites, SharedPlatformInviteLedger);
from_ref_field!(tenant_attachments, SharedTenantAttachments);
from_ref_field!(scim, SharedScimStore);

/// Services the login handler needs, grouped so the route signature stays flat.
#[derive(Clone)]
pub struct LoginServices {
    pub auth: SharedAuth,
    pub catalog: SharedCatalog,
    pub users: SharedUsers,
    pub sessions: SharedSessions,
    pub captchas: SharedCaptchas,
    pub mfa: SharedLoginMfa,
    pub tenant_scope: SharedTenantScope,
    pub products: crate::SharedProductRegistry,
    pub cookie: SecureSessionCookie,
    pub trust: TrustForwarded,
}

impl axum::extract::FromRef<SystemState> for LoginServices {
    fn from_ref(state: &SystemState) -> Self {
        Self {
            auth: state.auth.clone(),
            catalog: state.catalog.clone(),
            users: state.users.clone(),
            sessions: state.sessions.clone(),
            captchas: state.captchas.clone(),
            mfa: state.login_mfa.clone(),
            tenant_scope: state.tenant_scope.clone(),
            products: state.products.clone(),
            cookie: SecureSessionCookie(state.cookie_secure),
            trust: TrustForwarded(state.trust_forwarded),
        }
    }
}

impl axum::extract::FromRef<SystemState> for SecureSessionCookie {
    fn from_ref(state: &SystemState) -> Self {
        Self(state.cookie_secure)
    }
}

impl axum::extract::FromRef<SystemState> for TrustForwarded {
    fn from_ref(state: &SystemState) -> Self {
        Self(state.trust_forwarded)
    }
}

/// Optional peer address from Axum `ConnectInfo` (when serve installs it).
#[derive(Debug, Clone, Copy)]
pub struct PeerAddr(pub Option<SocketAddr>);

impl<S> axum::extract::FromRequestParts<S> for PeerAddr
where
    S: Send + Sync,
{
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut http::request::Parts,
        _state: &S,
    ) -> Result<Self, Self::Rejection> {
        let addr = parts
            .extensions
            .get::<axum::extract::ConnectInfo<SocketAddr>>()
            .map(|info| info.0);
        Ok(PeerAddr(addr))
    }
}
