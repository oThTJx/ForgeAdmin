use std::fmt;

use serde::{Deserialize, Serialize};

use super::error::{CoreError, CoreResult};

/// Stable module identity. Prefer dotted names: `forge.data`, `app.orders`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ModuleId(pub &'static str);

impl ModuleId {
    pub const fn new(id: &'static str) -> Self {
        Self(id)
    }

    pub fn as_str(&self) -> &'static str {
        self.0
    }
}

impl fmt::Display for ModuleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl From<&'static str> for ModuleId {
    fn from(value: &'static str) -> Self {
        Self::new(value)
    }
}

/// Opaque scope identity for diagnostics.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ScopeId(pub u64);

/// Maximum accepted tenant id length.
pub const TENANT_ID_MAX_LEN: usize = 64;

/// Canonical tenant id shape.
///
/// Tenant ids appear in object keys (`run/{tenant}/…`), budget scopes, route
/// scopes, and identity attributes. Restrict them to a path-safe, lowercase
/// token so a stored tenant can never change an object-key prefix or address a
/// different logical bucket.
pub fn is_valid_tenant_id(value: &str) -> bool {
    if value.is_empty() || value.len() > TENANT_ID_MAX_LEN {
        return false;
    }
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return false;
    }
    chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// Trim and validate a tenant id at an ingress boundary.
pub fn validate_tenant_id(raw: &str) -> CoreResult<String> {
    let value = raw.trim();
    if value.is_empty() {
        return Err(CoreError::Message("tenant id must not be empty".into()));
    }
    if !is_valid_tenant_id(value) {
        return Err(CoreError::Message(format!(
            "invalid tenant id `{value}`: expected 1-{TENANT_ID_MAX_LEN} lowercase ASCII letters, digits, `-` or `_`"
        )));
    }
    Ok(value.to_string())
}

/// Tenant dimension (validated non-empty, path-safe).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct TenantId(String);

impl TryFrom<String> for TenantId {
    type Error = String;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        validate_tenant_id(&value)
            .map(Self)
            .map_err(|error| error.to_string())
    }
}

impl TenantId {
    pub fn new(id: impl Into<String>) -> CoreResult<Self> {
        validate_tenant_id(&id.into()).map(Self)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for TenantId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Maximum accepted idempotency key length (bytes as chars).
pub const IDEMPOTENCY_KEY_MAX_LEN: usize = 128;

/// Idempotency key newtype (no UUID generation in the kernel).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct IdempotencyKey(String);

impl IdempotencyKey {
    pub fn new(key: impl Into<String>) -> CoreResult<Self> {
        let key = key.into();
        if key.is_empty() {
            return Err(CoreError::Message(
                "idempotency key must not be empty".into(),
            ));
        }
        if key.len() > IDEMPOTENCY_KEY_MAX_LEN {
            return Err(CoreError::Message(format!(
                "idempotency key exceeds {IDEMPOTENCY_KEY_MAX_LEN} characters"
            )));
        }
        Ok(Self(key))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for IdempotencyKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
