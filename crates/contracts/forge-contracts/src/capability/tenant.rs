//! Trusted tenant scope for Capability / assistant invocation.

use forge_kernel::core::{identity_tenant, Identity, TenantId, SINGLE_TENANT_ID};
use serde::{Deserialize, Serialize};

/// Host tenant enforcement mode for capability / assistant paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TenantMode {
    /// Always resolve to the reserved `default` tenant.
    Single,
    /// Require a trusted tenant claim; missing → error (never invent default).
    Multi,
}

/// Host-resolved tenant boundary. Never taken from model tool arguments.
///
/// ADR-031 §7: envelopes carry `Tenant` or explicit platform `Global` only.
/// `FORGE_TENANT_MODE=single` stamps `Tenant(default)`, not a third variant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TenantScope {
    Tenant(TenantId),
    /// Explicit platform/global context. Business rows never use this.
    Global,
}

impl TenantScope {
    /// Reserved deployment-local tenant (`default`) used by `TenantMode::Single`.
    pub fn default_tenant() -> Self {
        Self::Tenant(TenantId::new(SINGLE_TENANT_ID).expect("reserved tenant id"))
    }

    /// Resolve an optional raw tenant id: `Some(id)` → tenant (validated),
    /// `None` → explicit platform `Global`.
    pub fn from_raw(raw: Option<&str>) -> Result<Self, String> {
        match raw {
            Some(id) => TenantId::new(id)
                .map(Self::Tenant)
                .map_err(|e| e.to_string()),
            None => Ok(Self::Global),
        }
    }

    pub fn scope_key(&self) -> String {
        match self {
            Self::Tenant(id) => format!("tenant:{}", id.as_str()),
            Self::Global => "global".into(),
        }
    }

    pub fn as_tenant_id(&self) -> Option<&TenantId> {
        match self {
            Self::Global => None,
            Self::Tenant(id) => Some(id),
        }
    }
}

fn default_tenant_scope() -> Result<TenantScope, String> {
    Ok(TenantScope::default_tenant())
}

/// Read tenant from the canonical identity attribute [`TENANT_ATTR`].
///
/// - **single** → always `Tenant(default)` (ignores a missing claim).
/// - **multi** → require claim; error if missing (never invent default).
pub fn read_tenant_scope_from_identity(
    identity: &Identity,
    mode: TenantMode,
) -> Result<TenantScope, String> {
    match mode {
        TenantMode::Single => default_tenant_scope(),
        TenantMode::Multi => match identity_tenant(identity) {
            None => Err("tenant_required".into()),
            Some(raw) => TenantId::new(raw)
                .map(TenantScope::Tenant)
                .map_err(|e| e.to_string()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_kernel::core::{AttrMap, TENANT_ATTR};

    #[test]
    fn reads_canonical_tenant_attr_in_multi() {
        let identity = Identity {
            attrs: AttrMap::new().set(TENANT_ATTR, "acme"),
            ..Identity::default()
        };
        let scope = read_tenant_scope_from_identity(&identity, TenantMode::Multi).unwrap();
        assert_eq!(scope.as_tenant_id().unwrap().as_str(), "acme");
    }

    #[test]
    fn multi_missing_attr_fails_closed() {
        let identity = Identity::default();
        let err = read_tenant_scope_from_identity(&identity, TenantMode::Multi).unwrap_err();
        assert_eq!(err, "tenant_required");
    }

    #[test]
    fn single_stamps_default_even_without_attr() {
        let identity = Identity::default();
        let scope = read_tenant_scope_from_identity(&identity, TenantMode::Single).unwrap();
        assert_eq!(scope.as_tenant_id().unwrap().as_str(), SINGLE_TENANT_ID);
    }

    #[test]
    fn single_ignores_foreign_attr() {
        let identity = Identity {
            attrs: AttrMap::new().set(TENANT_ATTR, "acme"),
            ..Identity::default()
        };
        let scope = read_tenant_scope_from_identity(&identity, TenantMode::Single).unwrap();
        assert_eq!(scope.as_tenant_id().unwrap().as_str(), SINGLE_TENANT_ID);
    }
}
