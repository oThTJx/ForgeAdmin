//! SettingsService: typed key registry, override resolution, audited writes.
//!
//! Resolution order for `key` + tenant: tenant row (`scope = tenant`,
//! `tenant_id = id`) → deployment row (`scope = deployment`, `tenant_id IS
//! NULL`) → registered default. The revision counter lives in the database so
//! multiple host replicas observe the same value.

use forge_admin_runtime::{AuditEntry, SharedAudit};
use forge_contracts::settings::{SettingsKey, SettingsScope, SettingsWriteAuthority};
use forge_kernel::core::TenantId;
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
    #[error("settings key `{key}` is deployment-scoped and takes no tenant")]
    TenantNotAllowed { key: String },
    #[error("settings storage: {0}")]
    Storage(String),
}

/// Where the effective value came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingsValueSource {
    Tenant,
    Deployment,
    Default,
}

impl SettingsValueSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tenant => "tenant",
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
    /// True when a `scope = tenant` override exists for the resolved tenant.
    pub has_tenant_override: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at_unix_ms: Option<u64>,
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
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

    /// Effective JSON value for `key` in the given tenant context.
    pub async fn value(&self, key: &str, tenant: Option<&TenantId>) -> SettingsResult<JsonValue> {
        let definition = self.key(key)?;
        if let Some(tenant) = tenant {
            if let Some(row) = self
                .store
                .read(SettingsScope::Tenant, Some(tenant.as_str()), key)
                .await?
            {
                return typed(&definition, row.value);
            }
        }
        if let Some(row) = self
            .store
            .read(SettingsScope::Deployment, None, key)
            .await?
        {
            return typed(&definition, row.value);
        }
        typed(&definition, definition.default.clone())
    }

    /// Typed bool read (the surface ADR-030 W3 consumes).
    pub async fn bool(&self, key: &str, tenant: Option<&TenantId>) -> SettingsResult<bool> {
        let definition = self.key(key)?;
        let value = self.value(key, tenant).await?;
        match value {
            JsonValue::Bool(value) => Ok(value),
            _ => Err(SettingsError::TypeMismatch {
                key: key.to_string(),
                expected: definition.value_type.as_str(),
            }),
        }
    }

    /// Every registered key projected for the given tenant context.
    pub async fn list(&self, tenant: Option<&TenantId>) -> SettingsResult<Vec<SettingsEntry>> {
        let rows = self.store.list().await?;
        let mut by_key: BTreeMap<(String, Option<String>, String), SettingsRow> = BTreeMap::new();
        for row in rows {
            by_key.insert(
                (
                    row.scope.as_str().to_string(),
                    row.tenant_id.clone(),
                    row.key.clone(),
                ),
                row,
            );
        }
        let definitions = self.keys();
        let mut entries = Vec::with_capacity(definitions.len());
        for definition in definitions {
            entries.push(project(&definition, tenant, &by_key)?);
        }
        Ok(entries)
    }

    /// Current DB-backed revision.
    pub async fn revision(&self) -> SettingsResult<u64> {
        self.store.revision().await
    }

    /// Validate and persist one typed write; audit the change.
    ///
    /// `authority` is resolved from the session principal by the HTTP layer and
    /// must match the registered key scope.
    pub async fn update(
        &self,
        key: &str,
        authority: SettingsWriteAuthority,
        tenant: Option<&TenantId>,
        value: JsonValue,
        remark: Option<String>,
        actor: Option<&str>,
    ) -> SettingsResult<(SettingsEntry, u64)> {
        let definition = self.key(key)?;
        // A deployment-scoped key is platform-only. A tenant-scoped key accepts
        // the platform deployment default and per-tenant overrides.
        match (definition.scope, authority.scope()) {
            (SettingsScope::Deployment, SettingsScope::Deployment) => {
                if tenant.is_some() {
                    return Err(SettingsError::TenantNotAllowed {
                        key: key.to_string(),
                    });
                }
            }
            (SettingsScope::Tenant, SettingsScope::Deployment) => {
                if tenant.is_some() {
                    return Err(SettingsError::TenantNotAllowed {
                        key: key.to_string(),
                    });
                }
            }
            (SettingsScope::Tenant, SettingsScope::Tenant) => {
                if tenant.is_none() {
                    return Err(SettingsError::TenantRequired {
                        key: key.to_string(),
                    });
                }
            }
            (expected, actual) => {
                return Err(SettingsError::ScopeMismatch {
                    key: key.to_string(),
                    expected: expected.as_str(),
                    actual: actual.as_str(),
                });
            }
        }
        if !definition.value_type.accepts(&value) {
            return Err(SettingsError::TypeMismatch {
                key: key.to_string(),
                expected: definition.value_type.as_str(),
            });
        }
        let tenant_raw = tenant.map(TenantId::as_str);
        let row_scope = authority.scope();
        let before = self
            .store
            .read(row_scope, tenant_raw, key)
            .await?
            .map(|row| row.value)
            .unwrap_or(JsonValue::Null);
        let now = now_ms();
        let revision = self
            .store
            .upsert(SettingsRow {
                id: format!("set_{}", uuid::Uuid::new_v4().simple()),
                scope: row_scope,
                tenant_id: tenant_raw.map(str::to_string),
                key: key.to_string(),
                value: value.clone(),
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
                SettingsScope::Deployment => SettingsValueSource::Deployment,
            },
            has_tenant_override: row_scope == SettingsScope::Tenant,
            updated_at_unix_ms: Some(now),
        };
        self.audit
            .append(AuditEntry::new(
                actor.map(str::to_string),
                "settings",
                Some(key.to_string()),
                "settings.write",
                Some(before),
                Some(entry.value.clone()),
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
    tenant: Option<&TenantId>,
    rows: &BTreeMap<(String, Option<String>, String), SettingsRow>,
) -> SettingsResult<SettingsEntry> {
    let lookup = |scope: SettingsScope, tenant: Option<&str>| {
        rows.get(&(
            scope.as_str().to_string(),
            tenant.map(str::to_string),
            definition.key.clone(),
        ))
    };
    let tenant_row = tenant.and_then(|tenant| lookup(SettingsScope::Tenant, Some(tenant.as_str())));
    let deployment_row = lookup(SettingsScope::Deployment, None);
    let (value, source, updated_at) = if let Some(row) = tenant_row {
        (
            row.value.clone(),
            SettingsValueSource::Tenant,
            Some(row.updated_at_unix_ms),
        )
    } else if let Some(row) = deployment_row {
        (
            row.value.clone(),
            SettingsValueSource::Deployment,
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
        has_tenant_override: tenant_row.is_some(),
        updated_at_unix_ms: updated_at,
    })
}
