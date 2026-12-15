//! System module contract surface. Hosts may depend on this crate for DI DTOs;
//! other modules must not import `forge-module-system` impl (ADR-023).

use forge_auth::{SessionStore, TotpAccount, WebAuthnCredential};
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub const MODULE_ID: &str = "forge.module.system";

/// Single-use MFA pending tickets after password ok (TTL ≤ 5m).
pub const MFA_PENDING_TTL_SECS: u64 = 5 * 60;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MfaPendingTicket {
    pub token: String,
    pub user_id: String,
    pub client_ip: Option<String>,
    pub factors: Vec<String>,
    pub expires_at_unix: u64,
    /// Session binding chosen at password-ok (ADR-031). Carried through MFA.
    #[serde(default)]
    pub binding_kind: Option<String>,
    #[serde(default)]
    pub tenant_id: Option<String>,
}

pub type MfaPendingFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

pub trait MfaPendingStore: Send + Sync {
    fn save<'a>(&'a self, ticket: MfaPendingTicket) -> MfaPendingFuture<'a, ()>;
    /// Non-consuming read. Same expiry/IP rules as [`Self::consume`], no delete.
    fn peek<'a>(
        &'a self,
        token: &'a str,
        now: u64,
        client_ip: Option<&'a str>,
    ) -> MfaPendingFuture<'a, Option<MfaPendingTicket>>;
    /// Consume (single use). None when missing/expired.
    fn consume<'a>(
        &'a self,
        token: &'a str,
        now: u64,
        client_ip: Option<&'a str>,
    ) -> MfaPendingFuture<'a, Option<MfaPendingTicket>>;
}

pub type SharedMfaPending = Arc<dyn MfaPendingStore>;

pub type TotpFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

pub trait TotpStore: Send + Sync {
    fn get<'a>(&'a self, user_id: &'a str) -> TotpFuture<'a, Option<TotpAccount>>;
    /// Persist enrollment draft (`confirmed = false`).
    fn save<'a>(&'a self, user_id: &'a str, account: TotpAccount) -> TotpFuture<'a, ()>;
    /// Persist after first successful code (`confirmed = true`).
    fn confirm<'a>(&'a self, user_id: &'a str, account: TotpAccount) -> TotpFuture<'a, ()>;
    fn delete<'a>(&'a self, user_id: &'a str) -> TotpFuture<'a, ()>;
    fn is_enabled<'a>(&'a self, user_id: &'a str) -> TotpFuture<'a, bool>;
}

pub type SharedTotpStore = Arc<dyn TotpStore>;

pub type WebAuthnCredFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

pub trait WebAuthnCredStore: Send + Sync {
    fn list_for_user<'a>(
        &'a self,
        user_id: &'a str,
    ) -> WebAuthnCredFuture<'a, Vec<WebAuthnCredential>>;
    fn get<'a>(&'a self, id: &'a str) -> WebAuthnCredFuture<'a, Option<WebAuthnCredential>>;
    fn save<'a>(&'a self, cred: WebAuthnCredential) -> WebAuthnCredFuture<'a, ()>;
    fn update_sign_count<'a>(&'a self, id: &'a str, count: u32) -> WebAuthnCredFuture<'a, ()>;
    fn revoke<'a>(&'a self, id: &'a str, user_id: &'a str) -> WebAuthnCredFuture<'a, ()>;
}

pub type SharedWebAuthnCreds = Arc<dyn WebAuthnCredStore>;

pub type SharedSessions = Arc<dyn SessionStore>;

/// Bundled MFA seams for login (Totp / pending / sessions / WebAuthn creds).
pub struct LoginMfaDeps {
    pub totp: SharedTotpStore,
    pub pending: SharedMfaPending,
    pub sessions: SharedSessions,
    /// Credential store only. Assertion ceremonies take `SharedWebAuthn` separately.
    pub webauthn_creds: SharedWebAuthnCreds,
}

pub type SharedLoginMfa = Arc<LoginMfaDeps>;
