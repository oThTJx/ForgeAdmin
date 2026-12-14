//! Trusted tenant scope for Capability / assistant invocation.

use forge_kernel::core::{identity_tenant, Identity, TenantId};
use serde::{Deserialize, Serialize};

/// Host-resolved tenant boundary. Never taken from model tool arguments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TenantScope {
    SingleTenant,
    Tenant(TenantId),
}

impl TenantScope {
    pub fn scope_key(&self) -> String {
        match self {
            Self::SingleTenant => "single-tenant".into(),
            Self::Tenant(id) => format!("tenant:{}", id.as_str()),
        }
    }

    pub fn as_tenant_id(&self) -> Option<&TenantId> {
        match self {
            Self::SingleTenant => None,
            Self::Tenant(id) => Some(id),
        }
    }
}

/// Read tenant from the canonical identity attribute [`TENANT_ATTR`].
pub fn read_tenant_scope_from_identity(identity: &Identity) -> Result<TenantScope, String> {
    match identity_tenant(identity) {
        None => Ok(TenantScope::SingleTenant),
        Some(raw) => TenantId::new(raw)
            .map(TenantScope::Tenant)
            .map_err(|e| e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_kernel::core::{AttrMap, TENANT_ATTR};

    #[test]
    fn reads_canonical_tenant_attr() {
        let mut identity = Identity::default();
        identity.attrs = AttrMap::new().set(TENANT_ATTR, "acme");
        let scope = read_tenant_scope_from_identity(&identity).unwrap();
        assert_eq!(scope.as_tenant_id().unwrap().as_str(), "acme");
    }

    #[test]
    fn missing_attr_is_single_tenant() {
        let identity = Identity::default();
        assert!(matches!(
            read_tenant_scope_from_identity(&identity).unwrap(),
            TenantScope::SingleTenant
        ));
    }
}
