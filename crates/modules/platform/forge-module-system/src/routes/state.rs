//! Typed request state for system HTTP handlers (ADR-025).

use super::{
    SharedCaptchas, SharedCatalog, SharedHasher, SharedInvalidation, SharedSessions,
    SharedTotpVerifier, SharedUsers, SharedWebAuthn,
};
use crate::app_catalog::{SharedAppAccessPolicy, SharedAppCatalog};
use crate::enterprise_auth::{
    SharedApiKeys, SharedMfaPending, SharedTotpStore, SharedWebAuthnCreds,
};
use crate::tenant::SharedTenantScope;
use forge_admin_runtime::{AdminRuntime, PermissionPolicy, SharedAudit};
use forge_auth::SharedAuth;
use forge_module_messaging_api::MessagePublisher;
use forge_module_system_api::SharedLoginMfa;
use std::net::SocketAddr;
use std::sync::Arc;

pub type SharedPublisher = Arc<dyn MessagePublisher>;
pub type SharedAdminRuntime = Arc<AdminRuntime<PermissionPolicy>>;
pub type SharedPermissionCodes = Arc<Vec<String>>;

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
    /// Boot-derived application catalog (ADR-030): login, grants, menus.
    pub app_catalog: SharedAppCatalog,
    /// `ui.multi_app.enabled` read through the MT2 settings service.
    pub app_policy: SharedAppAccessPolicy,
    /// Pack includes + Admin route allowlists per application.
    pub shell_index: std::sync::Arc<crate::AppShellIndex>,
    /// Tenant-aware effective shell (product include overrides).
    pub shell_resolver: crate::SharedShellResolver,
    /// Declarative product catalog for tenant entitlement.
    pub products: crate::SharedProductRegistry,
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
from_ref_field!(app_policy, SharedAppAccessPolicy);
from_ref_field!(shell_index, std::sync::Arc<crate::AppShellIndex>);
from_ref_field!(shell_resolver, crate::SharedShellResolver);
from_ref_field!(products, crate::SharedProductRegistry);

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
