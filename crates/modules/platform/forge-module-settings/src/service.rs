//! SettingsService: typed key registry, override resolution, audited writes.
//!
//! Resolution is strict per explicit scope (`deployment | tenant |
//! tenant_product`): a row at the addressed scope or the registered default.
//! There is no cross-scope fallback. The revision counter lives in the database
//! so multiple host replicas observe the same value.

use forge_admin_runtime::{AuditEntry, SharedAudit};
use forge_contracts::settings::{SettingsKey, SettingsScope, SettingsWriteAuthority};
use serde::Serialize;
use serde_json::Value as JsonValue;
use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use crate::store::{SettingsRow, SettingsStore};

pub type SettingsResult<T> = Result<T, SettingsError>;

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum SettingsError {
    #[error("settings key is not registered: {0}")]
    UnknownKey(String),
    #[error("duplicate settings key contribution: {0}")]
    DuplicateKey(String),
    #[error("invalid settings key: {0}")]
    InvalidKey(String),
    #[error("settings value for `{key}` must be a {expected}")]
    TypeMismatch { key: String, expected: &'static str },
    #[error("settings key `{key}` is {expected}-scoped and cannot be written as {actual}-scoped")]
    ScopeMismatch {
        key: String,
        expected: &'static str,
        actual: &'static str,
    },
    #[error("settings key `{key}` requires a tenant context")]
    TenantRequired { key: String },
    #[error("settings key `{key}` is deployment-scoped and takes no tenant or product")]
    TenantNotAllowed { key: String },
    #[error("settings key `{key}` requires a tenant product context")]
    TenantProductRequired { key: String },
    #[error("settings key `{key}` takes no tenant product")]
    TenantProductNotAllowed { key: String },
    #[error("settings storage: {0}")]
    Storage(String),
}

/// Where the effective value came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingsValueSource {
    Tenant,
    TenantProduct,
    Deployment,
    Default,
}

impl SettingsValueSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tenant => "tenant",
            Self::TenantProduct => "tenant_product",
            Self::Deployment => "deployment",
            Self::Default => "default",
        }
    }
}

/// Admin-facing projection of one registered key.
#[derive(Debug, Clone, Serialize)]
pub struct SettingsEntry {
    pub key: String,
    pub value_type: &'static str,
    pub scope: &'static str,
    pub group: String,
    pub title_i18n: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub default: JsonValue,
    pub value: JsonValue,
    pub source: SettingsValueSource,
    /// Tenant-product instance addressed by the context, when present.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tenant_product_id: Option<String>,
    /// True when a `scope = tenant` override exists for the resolved tenant.
    pub has_tenant_override: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at_unix_ms: Option<u64>,
}


const ENC_PREFIX: &str = "enc:v1:";

fn secret_cipher() -> SettingsResult<aes_gcm::Aes256Gcm> {
    use aes_gcm::KeyInit;
    use sha2::{Digest, Sha256};
    let raw = std::env::var("FORGE_SETTINGS_ENCRYPTION_KEY")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            SettingsError::Storage(
                "FORGE_SETTINGS_ENCRYPTION_KEY is required for secret settings".into(),
            )
        })?;
    let key = Sha256::digest(raw.as_bytes());
    aes_gcm::Aes256Gcm::new_from_slice(&key)
        .map_err(|_| SettingsError::Storage("invalid settings encryption key".into()))
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn hex_decode(value: &str) -> Option<Vec<u8>> {
    if value.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(value.len() / 2);
    for i in (0..value.len()).step_by(2) {
        out.push(u8::from_str_radix(&value[i..i + 2], 16).ok()?);
    }
    Some(out)
}

fn protect_value(key: &str, value: JsonValue) -> SettingsResult<JsonValue> {
    if !crate::keys::is_secret_key(key) {
        return Ok(value);
    }
    let Some(plain) = value.as_str() else {
        return Ok(value);
    };
    use aes_gcm::aead::Aead;
    let cipher = secret_cipher()?;
    let nonce_bytes = uuid::Uuid::new_v4();
    let nonce = aes_gcm::Nonce::from_slice(&nonce_bytes.as_bytes()[..12]);
    let sealed = cipher
        .encrypt(nonce, plain.as_bytes())
        .map_err(|_| SettingsError::Storage("settings encryption failed".into()))?;
    Ok(JsonValue::String(format!(
        "{ENC_PREFIX}{}:{}",
        hex_encode(&nonce_bytes.as_bytes()[..12]),
        hex_encode(&sealed)
    )))
}

fn unprotect_value(key: &str, value: JsonValue) -> SettingsResult<JsonValue> {
    if !crate::keys::is_secret_key(key) {
        return Ok(value);
    }
    let Some(encoded) = value.as_str() else {
        return Ok(value);
    };
    if encoded.is_empty() {
        return Ok(value);
    }
    let Some(rest) = encoded.strip_prefix(ENC_PREFIX) else {
        return Err(SettingsError::Storage(
            "secret settings value is not encrypted".into(),
        ));
    };
    let Some((nonce_hex, cipher_hex)) = rest.split_once(':') else {
        return Err(SettingsError::Storage(
            "secret settings value is malformed".into(),
        ));
    };
    let Some(nonce) = hex_decode(nonce_hex) else {
        return Err(SettingsError::Storage(
            "secret settings nonce is malformed".into(),
        ));
    };
    let Some(data) = hex_decode(cipher_hex) else {
        return Err(SettingsError::Storage(
            "secret settings ciphertext is malformed".into(),
        ));
    };
    use aes_gcm::aead::Aead;
    let cipher = secret_cipher()?;
    let plain = cipher
        .decrypt(aes_gcm::Nonce::from_slice(&nonce), data.as_slice())
        .map_err(|_| SettingsError::Storage("settings decryption failed".into()))?;
    let text = String::from_utf8(plain)
        .map_err(|_| SettingsError::Storage("settings plaintext invalid".into()))?;
    Ok(JsonValue::String(text))
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

/// Explicit settings context for one request/task. Missing pieces fail closed
/// for scoped keys instead of falling back to another scope.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SettingsContext {
    pub tenant_id: Option<String>,
    pub tenant_product_id: Option<String>,
}

impl SettingsContext {
    pub fn deployment() -> Self {
        Self::default()
    }

    pub fn tenant(tenant_id: impl Into<String>) -> Self {
        Self {
            tenant_id: Some(tenant_id.into()),
            tenant_product_id: None,
        }
    }

    pub fn tenant_product(tenant_id: impl Into<String>, tenant_product_id: impl Into<String>) -> Self {
        Self {
            tenant_id: Some(tenant_id.into()),
            tenant_product_id: Some(tenant_product_id.into()),
        }
    }

    fn tenant_raw(&self) -> Option<&str> {
        self.tenant_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
    }

    fn product_raw(&self) -> Option<&str> {
        self.tenant_product_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
    }
}

pub struct SettingsService {
    store: Arc<dyn SettingsStore>,
    audit: SharedAudit,
    keys: RwLock<BTreeMap<String, SettingsKey>>,
}

impl SettingsService {
    pub fn new(store: Arc<dyn SettingsStore>, audit: SharedAudit) -> Self {
        Self {
            store,
            audit,
            keys: RwLock::new(BTreeMap::new()),
        }
    }

    /// Replace the typed registry. Used by the module (own keys) and by the
    /// host after merging every Module's `SettingsKeyContribution`.
    pub fn set_keys(&self, keys: Vec<SettingsKey>) -> SettingsResult<()> {
        let mut staged = BTreeMap::new();
        for key in keys {
            key.validate().map_err(SettingsError::InvalidKey)?;
            if staged.insert(key.key.clone(), key.clone()).is_some() {
                return Err(SettingsError::DuplicateKey(key.key));
            }
        }
        *self.keys.write().expect("settings keys") = staged;
        Ok(())
    }

    pub fn keys(&self) -> Vec<SettingsKey> {
        self.keys
            .read()
            .expect("settings keys")
            .values()
            .cloned()
            .collect()
    }

    pub fn key(&self, key: &str) -> SettingsResult<SettingsKey> {
        self.keys
            .read()
            .expect("settings keys")
            .get(key)
            .cloned()
            .ok_or_else(|| SettingsError::UnknownKey(key.to_string()))
    }

    fn row_locator<'a>(
        definition: &SettingsKey,
        context: &'a SettingsContext,
    ) -> SettingsResult<(SettingsScope, Option<&'a str>, Option<&'a str>)> {
        match definition.scope {
            SettingsScope::Deployment => {
                if context.tenant_id.is_some() {
                    return Err(SettingsError::TenantNotAllowed {
                        key: definition.key.clone(),
                    });
                }
                Ok((SettingsScope::Deployment, None, None))
            }
            SettingsScope::Tenant => {
                if context.tenant_product_id.is_some() {
                    return Err(SettingsError::TenantProductNotAllowed {
                        key: definition.key.clone(),
                    });
                }
                let tenant = context.tenant_raw().ok_or_else(|| {
                    SettingsError::TenantRequired {
                        key: definition.key.clone(),
                    }
                })?;
                Ok((SettingsScope::Tenant, Some(tenant), None))
            }
            SettingsScope::TenantProduct => {
                let tenant = context.tenant_raw().ok_or_else(|| {
                    SettingsError::TenantRequired {
                        key: definition.key.clone(),
                    }
                })?;
                let product = context.product_raw().ok_or_else(|| {
                    SettingsError::TenantProductRequired {
                        key: definition.key.clone(),
                    }
                })?;
                Ok((SettingsScope::TenantProduct, Some(tenant), Some(product)))
            }
        }
    }

    /// Effective JSON value for `key` at its registered scope. No cross-scope
    /// fallback: an unset row returns the key's registered default.
    pub async fn value(
        &self,
        key: &str,
        context: &SettingsContext,
    ) -> SettingsResult<JsonValue> {
        let definition = self.key(key)?;
        let (scope, tenant, product) = Self::row_locator(&definition, context)?;
        if let Some(row) = self.store.read(scope, tenant, product, key).await? {
            let value = unprotect_value(key, row.value)?;
            return typed(&definition, value);
        }
        typed(&definition, definition.default.clone())
    }

    /// Deployment-only read used by the system transactional channel: ignores
    /// tenant/product overrides entirely and falls back to `FORGE_SYSTEM_*` env
    /// values for strip SKUs without a settings store.
    pub async fn deployment_or_env(&self, key: &str) -> SettingsResult<JsonValue> {
        let definition = self.key(key)?;
        if let Some(row) = self
            .store
            .read(SettingsScope::Deployment, None, None, key)
            .await?
        {
            let value = unprotect_value(key, row.value)?;
            return typed(&definition, value);
        }
        if let Some(value) = crate::keys::system_channel_env_value(key, definition.value_type) {
            return typed(&definition, value);
        }
        typed(&definition, definition.default.clone())
    }

    /// Typed bool read at the key's scope.
    pub async fn bool(&self, key: &str, context: &SettingsContext) -> SettingsResult<bool> {
        let definition = self.key(key)?;
        let value = self.value(key, context).await?;
        match value {
            JsonValue::Bool(value) => Ok(value),
            _ => Err(SettingsError::TypeMismatch {
                key: key.to_string(),
                expected: definition.value_type.as_str(),
            }),
        }
    }

    /// Every registered key projected for the given context (strict per key
    /// scope, no fallback).
    pub async fn list(&self, context: &SettingsContext) -> SettingsResult<Vec<SettingsEntry>> {
        let rows = self.store.list().await?;
        let mut by_key: BTreeMap<(String, Option<String>, Option<String>, String), SettingsRow> =
            BTreeMap::new();
        for mut row in rows {
            row.value = unprotect_value(&row.key, row.value)?;
            by_key.insert(
                (
                    row.scope.as_str().to_string(),
                    row.tenant_id.clone(),
                    row.tenant_product_id.clone(),
                    row.key.clone(),
                ),
                row,
            );
        }
        let definitions = self.keys();
        let mut entries = Vec::with_capacity(definitions.len());
        for definition in definitions {
            entries.push(project(&definition, context, &by_key)?);
        }
        Ok(entries)
    }

    /// Current DB-backed revision.
    pub async fn revision(&self) -> SettingsResult<u64> {
        self.store.revision().await
    }

    /// Validate and persist one typed write; audit the change.
    pub async fn update(
        &self,
        key: &str,
        authority: SettingsWriteAuthority,
        context: &SettingsContext,
        value: JsonValue,
        remark: Option<String>,
        actor: Option<&str>,
    ) -> SettingsResult<(SettingsEntry, u64)> {
        let definition = self.key(key)?;
        match authority {
            SettingsWriteAuthority::Deployment => {
                if context.tenant_id.is_some() {
                    return Err(SettingsError::TenantNotAllowed {
                        key: key.to_string(),
                    });
                }
            }
            SettingsWriteAuthority::Tenant => {
                if context.tenant_product_id.is_some() {
                    return Err(SettingsError::TenantProductNotAllowed {
                        key: key.to_string(),
                    });
                }
            }
            SettingsWriteAuthority::TenantProduct => {}
        }
        let row_scope = authority.scope();
        if definition.scope != row_scope {
            return Err(SettingsError::ScopeMismatch {
                key: key.to_string(),
                expected: definition.scope.as_str(),
                actual: row_scope.as_str(),
            });
        }
        let (scope, tenant_raw, product_raw) = Self::row_locator(&definition, context)?;
        if scope != row_scope {
            return Err(SettingsError::ScopeMismatch {
                key: key.to_string(),
                expected: definition.scope.as_str(),
                actual: scope.as_str(),
            });
        }
        if !definition.value_type.accepts(&value) {
            return Err(SettingsError::TypeMismatch {
                key: key.to_string(),
                expected: definition.value_type.as_str(),
            });
        }
        let before = match self.store.read(row_scope, tenant_raw, product_raw, key).await? {
            Some(row) => unprotect_value(key, row.value)?,
            None => JsonValue::Null,
        };
        let stored_value = protect_value(key, value.clone())?;
        let now = now_ms();
        let revision = self
            .store
            .upsert(SettingsRow {
                id: format!("set_{}", uuid::Uuid::new_v4().simple()),
                scope: row_scope,
                tenant_id: tenant_raw.map(str::to_string),
                tenant_product_id: product_raw.map(str::to_string),
                key: key.to_string(),
                value: stored_value,
                remark,
                updated_at_unix_ms: now,
            })
            .await?;
        let entry = SettingsEntry {
            key: definition.key.clone(),
            value_type: definition.value_type.as_str(),
            scope: definition.scope.as_str(),
            group: definition.group.clone(),
            title_i18n: definition.title_i18n.clone(),
            description: definition.description.clone(),
            default: definition.default.clone(),
            value,
            source: match row_scope {
                SettingsScope::Tenant => SettingsValueSource::Tenant,
                SettingsScope::TenantProduct => SettingsValueSource::TenantProduct,
                SettingsScope::Deployment => SettingsValueSource::Deployment,
            },
            tenant_product_id: product_raw.map(str::to_string),
            has_tenant_override: row_scope == SettingsScope::Tenant,
            updated_at_unix_ms: Some(now),
        };
        let audit_value = |value: JsonValue| -> JsonValue {
            if crate::keys::is_secret_key(key)
                && value.as_str().is_some_and(|raw| !raw.is_empty())
            {
                JsonValue::String("***".into())
            } else {
                value
            }
        };
        self.audit
            .append(AuditEntry::new(
                actor.map(str::to_string),
                "settings",
                Some(key.to_string()),
                "settings.write",
                Some(audit_value(before)),
                Some(audit_value(entry.value.clone())),
            ))
            .await
            .map_err(SettingsError::Storage)?;
        Ok((entry, revision))
    }
}

fn typed(definition: &SettingsKey, value: JsonValue) -> SettingsResult<JsonValue> {
    if !definition.value_type.accepts(&value) {
        return Err(SettingsError::TypeMismatch {
            key: definition.key.clone(),
            expected: definition.value_type.as_str(),
        });
    }
    Ok(value)
}

fn project(
    definition: &SettingsKey,
    context: &SettingsContext,
    rows: &BTreeMap<(String, Option<String>, Option<String>, String), SettingsRow>,
) -> SettingsResult<SettingsEntry> {
    let (scope, tenant_raw, product_raw) = SettingsService::row_locator(definition, context)?;
    let row = rows.get(&(
        scope.as_str().to_string(),
        tenant_raw.map(str::to_string),
        product_raw.map(str::to_string),
        definition.key.clone(),
    ));
    let (value, source, updated_at) = if let Some(row) = row {
        (
            row.value.clone(),
            match scope {
                SettingsScope::Deployment => SettingsValueSource::Deployment,
                SettingsScope::Tenant => SettingsValueSource::Tenant,
                SettingsScope::TenantProduct => SettingsValueSource::TenantProduct,
            },
            Some(row.updated_at_unix_ms),
        )
    } else {
        (
            definition.default.clone(),
            SettingsValueSource::Default,
            None,
        )
    };
    if !definition.value_type.accepts(&value) {
        return Err(SettingsError::TypeMismatch {
            key: definition.key.clone(),
            expected: definition.value_type.as_str(),
        });
    }
    Ok(SettingsEntry {
        key: definition.key.clone(),
        value_type: definition.value_type.as_str(),
        scope: definition.scope.as_str(),
        group: definition.group.clone(),
        title_i18n: definition.title_i18n.clone(),
        description: definition.description.clone(),
        default: definition.default.clone(),
        value,
        source,
        tenant_product_id: product_raw.map(str::to_string),
        has_tenant_override: scope == SettingsScope::Tenant && row.is_some(),
        updated_at_unix_ms: updated_at,
    })
}
