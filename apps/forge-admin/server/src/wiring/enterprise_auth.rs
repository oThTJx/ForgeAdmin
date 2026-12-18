//! Enterprise auth host wiring: peppers, stores, API-key CompositeAuthGateway.

use forge_auth::{
    unix_now, AesGcmSecretCipher, AuthError, AuthFuture, AuthGateway, SessionRecord, SharedAuth,
    TotpVerifier, UserAccount, UserStatus, WebAuthnService,
};
use forge_data_postgres::PgDatabase;
use forge_kernel::core::Identity;
use forge_module_system::{
    PgApiKeyStore, PgMfaPendingStore, PgTotpStore, PgWebAuthnCredStore, SharedApiKeys,
    SharedMfaPending, SharedTotpStore, SharedTotpVerifier, SharedUsers, SharedWebAuthn,
    SharedWebAuthnCreds,
};
use sha2::{Digest, Sha256};
use std::sync::Arc;

use crate::config::{validate_secret, AppConfig, TenantMode};

pub struct EnterpriseAuthBundle {
    pub totp: SharedTotpStore,
    pub totp_verifier: SharedTotpVerifier,
    pub mfa_pending: SharedMfaPending,
    pub webauthn_creds: SharedWebAuthnCreds,
    pub webauthn: SharedWebAuthn,
    pub api_keys: SharedApiKeys,
    /// Wraps session auth so `forge_*` Bearer tokens authenticate as the actor user.
    pub auth: SharedAuth,
    pub tenant_mode: TenantMode,
}

pub fn build(
    config: &AppConfig,
    db: &PgDatabase,
    session_auth: SharedAuth,
    users: SharedUsers,
) -> Result<EnterpriseAuthBundle, String> {
    let loopback = forge_kernel::is_loopback_host(&config.listen.host);
    let mfa_pepper = resolve_pepper(config.mfa_pepper.as_deref(), loopback, "FORGE_MFA_PEPPER")?;
    let api_pepper = resolve_pepper(
        config.api_key_pepper.as_deref(),
        loopback,
        "FORGE_API_KEY_PEPPER",
    )?;

    let cipher_key = sha256_key(&mfa_pepper);
    let cipher = AesGcmSecretCipher::new(&cipher_key).map_err(|e| e.to_string())?;
    let totp_verifier: SharedTotpVerifier =
        Arc::new(TotpVerifier::new(Arc::new(cipher)).with_recovery_pepper(&mfa_pepper));
    let totp: SharedTotpStore = Arc::new(PgTotpStore::new(db.clone()));
    let mfa_pending: SharedMfaPending = Arc::new(PgMfaPendingStore::new(db.clone()));
    let webauthn_creds: SharedWebAuthnCreds = Arc::new(PgWebAuthnCredStore::new(db.clone()));

    let (rp_id, origin) = webauthn_rp(config);
    let webauthn: SharedWebAuthn = Arc::new(WebAuthnService::new(rp_id, origin));

    let api_keys: SharedApiKeys =
        Arc::new(PgApiKeyStore::new(db.clone(), &api_pepper).map_err(|e| e.to_string())?);

    let auth: SharedAuth = Arc::new(CompositeAuth {
        sessions: session_auth,
        api_keys: api_keys.clone(),
        users: users.clone(),
        tenant_mode: config.tenant_mode,
    });

    Ok(EnterpriseAuthBundle {
        totp,
        totp_verifier,
        mfa_pending,
        webauthn_creds,
        webauthn,
        api_keys,
        auth,
        tenant_mode: config.tenant_mode,
    })
}

fn webauthn_rp(config: &AppConfig) -> (String, String) {
    let origin = config
        .webauthn_origin
        .clone()
        .unwrap_or_else(|| "http://127.0.0.1:5180".into());
    let rp_id = config.webauthn_rp_id.clone().unwrap_or_else(|| {
        origin
            .parse::<http::Uri>()
            .ok()
            .and_then(|uri| uri.host().map(str::to_string))
            .unwrap_or_else(|| "localhost".into())
    });
    (rp_id, origin)
}

fn resolve_pepper(
    configured: Option<&str>,
    loopback: bool,
    env_name: &str,
) -> Result<Vec<u8>, String> {
    if let Some(raw) = configured {
        if !loopback {
            validate_secret(raw, env_name, 32)?;
        } else if raw.is_empty() {
            return Err(format!("{env_name} is empty"));
        }
        return Ok(raw.as_bytes().to_vec());
    }
    if loopback {
        tracing::warn!("{env_name} unset; using ephemeral loopback pepper (dev only)");
        return Ok(format!("forge-dev-{env_name}-pepper").into_bytes());
    }
    Err(format!("{env_name} is required for non-loopback binds"))
}

fn sha256_key(pepper: &[u8]) -> [u8; 32] {
    let hash = Sha256::digest(pepper);
    let mut key = [0u8; 32];
    key.copy_from_slice(&hash);
    key
}

/// Stamp or warn about the actor tenant attr based on host mode.
///
/// - **single**: always stamp the reserved `default` tenant when missing.
/// - **multi**: missing `tenant` attr must not be invented (fail closed downstream).
fn ensure_tenant_attr(user: &mut UserAccount, mode: TenantMode) {
    match mode {
        TenantMode::Single => {
            if user.attrs.get("tenant").is_none() {
                user.attrs.insert(
                    forge_kernel::core::TENANT_ATTR,
                    forge_kernel::core::SINGLE_TENANT_ID,
                );
            }
        }
        TenantMode::Multi => {
            if user.attrs.get("tenant").is_none() {
                tracing::warn!(
                    user_id = %user.id,
                    "FORGE_TENANT_MODE=multi but user has no tenant attr; requests will see empty scope"
                );
            }
        }
    }
}

struct CompositeAuth {
    sessions: SharedAuth,
    api_keys: SharedApiKeys,
    users: SharedUsers,
    tenant_mode: TenantMode,
}

/// Effective permission codes for an API key: the key never exceeds its actor.
///
/// Empty scopes inherit the actor's grants; otherwise the scopes are intersected
/// with the actor's materialized grants and a key entirely outside them is
/// rejected instead of silently downgraded to no access.
pub fn api_key_permissions<'a>(
    actor_grants: &'a [String],
    scopes: &'a [String],
) -> Result<Vec<String>, &'static str> {
    if scopes.is_empty() {
        return Ok(actor_grants.to_vec());
    }
    let effective: Vec<String> = scopes
        .iter()
        .filter(|code| actor_grants.contains(code))
        .cloned()
        .collect();
    if effective.is_empty() {
        return Err("api key scope outside actor grants");
    }
    Ok(effective)
}

impl AuthGateway for CompositeAuth {
    fn login<'a>(&'a self, username: &'a str, password: &'a str) -> AuthFuture<'a, SessionRecord> {
        self.sessions.login(username, password)
    }

    fn login_with_entry<'a>(
        &'a self,
        username: &'a str,
        password: &'a str,
        entry_id: Option<&'a str>,
    ) -> AuthFuture<'a, SessionRecord> {
        self.sessions.login_with_entry(username, password, entry_id)
    }

    fn login_with_context<'a>(
        &'a self,
        username: &'a str,
        password: &'a str,
        entry_id: Option<&'a str>,
        client_ip: Option<&'a str>,
    ) -> AuthFuture<'a, SessionRecord> {
        self.sessions
            .login_with_context(username, password, entry_id, client_ip)
    }

    fn authenticate<'a>(
        &'a self,
        token: &'a str,
    ) -> AuthFuture<'a, (SessionRecord, UserAccount, Identity)> {
        Box::pin(async move {
            if token.starts_with("forge_") {
                let meta = self
                    .api_keys
                    .authenticate(token, &[])
                    .await
                    .map_err(AuthError::Message)?
                    .map_err(AuthError::from)?;
                let user = self
                    .users
                    .find_by_id(&meta.actor)
                    .await?
                    .ok_or(AuthError::Unauthorized("api key actor missing"))?;
                if user.deleted || user.status != UserStatus::Active {
                    return Err(AuthError::Unauthorized("api key actor inactive"));
                }
                // A key never exceeds its actor: the scopes are intersected with
                // the account's materialized grants (shell ∩ roles), so a stale
                // or over-broad scope cannot widen authority. Empty scopes mean
                // "inherit the actor's grants".
                let permissions = api_key_permissions(&user.permissions, &meta.scopes)
                    .map_err(AuthError::Unauthorized)?;
                let mut account = user;
                account.permissions = permissions;
                ensure_tenant_attr(&mut account, self.tenant_mode);
                let identity = Identity {
                    user_id: Some(account.id.clone()),
                    entry: Some("admin".into()),
                    attrs: account.attrs.clone(), // after single-mode default stamp
                    perm_version: account.perm_version,
                };
                let tenant = match &meta.tenant {
                    forge_contracts::capability::TenantScope::Tenant(id) => {
                        forge_auth::TenantBinding::tenant(id.as_str())
                    }
                    forge_contracts::capability::TenantScope::Global => {
                        forge_auth::TenantBinding::Global
                    }
                };
                let session = SessionRecord::build(
                    format!("apikey:{}", meta.id),
                    account.id.clone(),
                    account.permissions.clone(),
                    account.perm_version,
                    Some("admin".into()),
                    unix_now(),
                    meta.expires_at,
                    tenant,
                    None,
                )
                .map_err(forge_auth::AuthError::Message)?;
                return Ok((session, account, identity));
            }
            let (session, mut account, mut identity) = self.sessions.authenticate(token).await?;
            ensure_tenant_attr(&mut account, self.tenant_mode);
            // Keep identity attrs aligned after single-mode default stamp (and
            // multi-mode membership attrs once Task 3 binds sessions).
            identity.attrs = account.attrs.clone();
            Ok((session, account, identity))
        })
    }

    fn logout<'a>(&'a self, session_id: &'a str) -> AuthFuture<'a, ()> {
        if session_id.starts_with("apikey:") {
            return Box::pin(async { Ok(()) });
        }
        self.sessions.logout(session_id)
    }
}

#[cfg(test)]
mod tests {
    use super::api_key_permissions;

    fn codes(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    #[test]
    fn scopes_are_capped_by_the_actor_grants() {
        let actor = codes(&["system.user.access", "orders.access"]);
        // A narrower key stays narrower.
        assert_eq!(
            api_key_permissions(&actor, &codes(&["orders.access"])).unwrap(),
            codes(&["orders.access"])
        );
        // A broader key is capped, not granted.
        assert_eq!(
            api_key_permissions(&actor, &codes(&["orders.access", "system.role.update"])).unwrap(),
            codes(&["orders.access"])
        );
        // Empty scopes inherit the actor.
        assert_eq!(api_key_permissions(&actor, &[]).unwrap(), actor);
        // Entirely outside the actor → rejected, never silently empty.
        assert_eq!(
            api_key_permissions(&actor, &codes(&["system.role.update"])).unwrap_err(),
            "api key scope outside actor grants"
        );
    }
}
