//! Opaque API keys with keyed-hash at-rest storage.
//!
//! Issued tokens look like `forge_<prefix>_<secret>`. Only an HMAC of the secret
//! is retained; metadata and admin views never see the plaintext.

use crate::error::{AuthError, AuthResult};
use crate::session::unix_now;
use forge_contracts::capability::TenantScope;
use forge_kernel::core::{Identity, TENANT_ATTR};
use hmac::{Hmac, Mac};
use rand_core::{OsRng, RngCore};
use sha2::Sha256;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use thiserror::Error;
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;

const TOKEN_PREFIX: &str = "forge";
const PUBLIC_PREFIX_BYTES: usize = 8;
const SECRET_BYTES: usize = 24;

/// Public metadata for an API key. Never includes the secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiKeyMetadata {
    pub id: String,
    pub actor: String,
    pub scopes: Vec<String>,
    /// Trusted tenant boundary: `Tenant(id)` or explicit platform `Global`.
    pub tenant: TenantScope,
    /// Optional tenant-product instance this key is confined to.
    pub tenant_product_id: Option<String>,
    /// Optional feature (application) this key is confined to.
    pub feature: Option<String>,
    pub expires_at: Option<u64>,
    pub last_used_at: Option<u64>,
}

/// Per-request scope the caller wants to reach with this key.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RequestContext {
    pub tenant: Option<String>,
    pub tenant_product_id: Option<String>,
    pub feature: Option<String>,
}

/// One-time view of a newly issued key.
#[derive(Debug, Clone)]
pub struct IssuedApiKey {
    /// Full plaintext token — show once; never persist.
    pub plaintext: String,
    pub metadata: ApiKeyMetadata,
}

#[derive(Debug, Clone)]
pub struct ApiKeyRecord {
    pub metadata: ApiKeyMetadata,
    /// Hex-encoded HMAC-SHA256(pepper, secret).
    pub secret_hash: String,
    pub prefix: String,
    pub revoked: bool,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ApiKeyError {
    #[error("invalid api key")]
    InvalidCredentials,
    #[error("api key expired")]
    Expired,
    #[error("api key revoked")]
    Revoked,
    #[error("insufficient api key scope: missing {missing}")]
    InsufficientScope { missing: String },
    #[error("api key not found")]
    NotFound,
    #[error("api key tenant does not match the request")]
    TenantMismatch,
    #[error("api key product does not match the request")]
    ProductMismatch,
    #[error("api key feature does not match the request")]
    FeatureMismatch,
    #[error("{0}")]
    Message(String),
}

impl From<ApiKeyError> for AuthError {
    fn from(value: ApiKeyError) -> Self {
        match value {
            ApiKeyError::InvalidCredentials | ApiKeyError::NotFound => {
                AuthError::InvalidCredentials
            }
            ApiKeyError::Expired | ApiKeyError::Revoked => {
                AuthError::Unauthorized("api key inactive")
            }
            ApiKeyError::InsufficientScope { .. } => AuthError::Forbidden("api_key.scope"),
            ApiKeyError::TenantMismatch
            | ApiKeyError::ProductMismatch
            | ApiKeyError::FeatureMismatch => AuthError::Forbidden("api_key.binding"),
            ApiKeyError::Message(m) => AuthError::Message(m),
        }
    }
}

/// In-memory API key issuer / verifier. Product hosts may later wrap a durable store
/// behind the same issue / authenticate / revoke surface.
#[derive(Clone)]
pub struct ApiKeyAuthenticator {
    pepper: Arc<Vec<u8>>,
    by_id: Arc<Mutex<HashMap<String, ApiKeyRecord>>>,
    by_prefix: Arc<Mutex<HashMap<String, String>>>,
}

impl ApiKeyAuthenticator {
    pub fn new(pepper: impl AsRef<[u8]>) -> Self {
        let pepper = pepper.as_ref().to_vec();
        assert!(
            !pepper.is_empty(),
            "ApiKeyAuthenticator requires a non-empty pepper"
        );
        Self {
            pepper: Arc::new(pepper),
            by_id: Arc::new(Mutex::new(HashMap::new())),
            by_prefix: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn issue(
        &self,
        actor: impl Into<String>,
        scopes: impl IntoIterator<Item = impl Into<String>>,
        expires_at: Option<u64>,
        tenant: TenantScope,
    ) -> AuthResult<IssuedApiKey> {
        self.issue_scoped(actor, scopes, expires_at, tenant, None, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn issue_scoped(
        &self,
        actor: impl Into<String>,
        scopes: impl IntoIterator<Item = impl Into<String>>,
        expires_at: Option<u64>,
        tenant: TenantScope,
        tenant_product_id: Option<String>,
        feature: Option<String>,
    ) -> AuthResult<IssuedApiKey> {
        let actor = actor.into();
        let mut scopes: Vec<String> = scopes.into_iter().map(Into::into).collect();
        scopes.sort();
        scopes.dedup();

        let id = Uuid::new_v4().to_string();
        let prefix = random_hex(PUBLIC_PREFIX_BYTES);
        let secret = random_hex(SECRET_BYTES);
        let plaintext = format!("{TOKEN_PREFIX}_{prefix}_{secret}");
        let secret_hash = keyed_hash(&self.pepper, &secret)?;

        let metadata = ApiKeyMetadata {
            id: id.clone(),
            actor,
            scopes,
            tenant,
            tenant_product_id,
            feature,
            expires_at,
            last_used_at: None,
        };
        let record = ApiKeyRecord {
            metadata: metadata.clone(),
            secret_hash,
            prefix: prefix.clone(),
            revoked: false,
        };

        {
            let mut by_id = self.by_id.lock().expect("poison");
            let mut by_prefix = self.by_prefix.lock().expect("poison");
            by_prefix.insert(prefix, id.clone());
            by_id.insert(id, record);
        }

        Ok(IssuedApiKey {
            plaintext,
            metadata,
        })
    }

    pub fn authenticate(
        &self,
        raw_key: &str,
        required_scopes: &[impl AsRef<str>],
    ) -> Result<ApiKeyMetadata, ApiKeyError> {
        let (prefix, secret) = parse_token(raw_key).ok_or(ApiKeyError::InvalidCredentials)?;

        let id = {
            let by_prefix = self.by_prefix.lock().expect("poison");
            by_prefix
                .get(&prefix)
                .cloned()
                .ok_or(ApiKeyError::InvalidCredentials)?
        };

        let expected_hash =
            keyed_hash(&self.pepper, &secret).map_err(|e| ApiKeyError::Message(e.to_string()))?;

        let mut by_id = self.by_id.lock().expect("poison");
        let record = by_id.get_mut(&id).ok_or(ApiKeyError::InvalidCredentials)?;

        if !constant_time_eq(&record.secret_hash, &expected_hash) {
            return Err(ApiKeyError::InvalidCredentials);
        }
        if record.revoked {
            return Err(ApiKeyError::Revoked);
        }
        if record
            .metadata
            .expires_at
            .is_some_and(|exp| unix_now() >= exp)
        {
            return Err(ApiKeyError::Expired);
        }
        for scope in required_scopes {
            let scope = scope.as_ref();
            if !record.metadata.scopes.iter().any(|s| s == scope) {
                return Err(ApiKeyError::InsufficientScope {
                    missing: scope.to_string(),
                });
            }
        }

        record.metadata.last_used_at = Some(unix_now());
        Ok(record.metadata.clone())
    }

    pub fn revoke(&self, id: &str) -> Result<(), ApiKeyError> {
        let mut by_id = self.by_id.lock().expect("poison");
        let record = by_id.get_mut(id).ok_or(ApiKeyError::NotFound)?;
        record.revoked = true;
        Ok(())
    }

    /// Authenticate and enforce the key's tenant / product / feature binding.
    ///
    /// A key bound to a tenant can only be used with that exact tenant in
    /// context; a missing context value fails closed (it cannot prove the
    /// request is inside the binding).
    pub fn validate(
        &self,
        raw_key: &str,
        required_scopes: &[impl AsRef<str>],
        context: &RequestContext,
    ) -> Result<ApiKeyMetadata, ApiKeyError> {
        let metadata = self.authenticate(raw_key, required_scopes)?;
        if let TenantScope::Tenant(tenant) = &metadata.tenant {
            if context.tenant.as_deref() != Some(tenant.as_str()) {
                return Err(ApiKeyError::TenantMismatch);
            }
        }
        if let Some(bound) = &metadata.tenant_product_id {
            if context.tenant_product_id.as_deref() != Some(bound.as_str()) {
                return Err(ApiKeyError::ProductMismatch);
            }
        }
        if let Some(bound) = &metadata.feature {
            if context.feature.as_deref() != Some(bound.as_str()) {
                return Err(ApiKeyError::FeatureMismatch);
            }
        }
        Ok(metadata)
    }

    pub fn metadata(&self, id: &str) -> Option<ApiKeyMetadata> {
        let by_id = self.by_id.lock().expect("poison");
        by_id.get(id).map(|r| r.metadata.clone())
    }

    /// Test / admin inspection of the stored record (still no plaintext secret).
    pub fn inspect_record(&self, id: &str) -> Option<ApiKeyRecord> {
        let by_id = self.by_id.lock().expect("poison");
        by_id.get(id).cloned()
    }

    pub fn identity_for(meta: &ApiKeyMetadata) -> Identity {
        let mut identity = Identity {
            user_id: Some(meta.actor.clone()),
            entry: None,
            attrs: Default::default(),
            perm_version: 0,
        };
        if let TenantScope::Tenant(tenant_id) = &meta.tenant {
            identity.attrs = identity.attrs.set(TENANT_ATTR, tenant_id.as_str());
        }
        identity
    }
}

fn parse_token(raw: &str) -> Option<(String, String)> {
    let mut parts = raw.splitn(3, '_');
    let kind = parts.next()?;
    let prefix = parts.next()?;
    let secret = parts.next()?;
    if kind != TOKEN_PREFIX || prefix.is_empty() || secret.is_empty() {
        return None;
    }
    // Reject extra underscores leaking into secret via splitn — secret may contain
    // only hex from our issuer, but callers may pass garbage; keep remainder intact.
    Some((prefix.to_string(), secret.to_string()))
}

fn keyed_hash(pepper: &[u8], secret: &str) -> AuthResult<String> {
    let mut mac =
        HmacSha256::new_from_slice(pepper).map_err(|e| AuthError::Message(e.to_string()))?;
    mac.update(secret.as_bytes());
    Ok(hex_encode(&mac.finalize().into_bytes()))
}

fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    OsRng.fill_bytes(&mut buf);
    hex_encode(&buf)
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.bytes().zip(b.bytes()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_roundtrip_shape() {
        let (prefix, secret) = parse_token("forge_abcd_secretvalue").unwrap();
        assert_eq!(prefix, "abcd");
        assert_eq!(secret, "secretvalue");
        assert!(parse_token("bad").is_none());
        assert!(parse_token("forge__x").is_none());
    }
}
