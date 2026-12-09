//! Trusted tenant scope for Capability / assistant invocation.

use forge_kernel::core::{Identity, TenantId};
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

/// Read tenant from a trusted identity attribute (`forge.tenant_id`).
pub fn read_tenant_scope_from_identity(identity: &Identity) -> Result<TenantScope, String> {
    match identity.attrs.get("forge.tenant_id") {
        None => Ok(TenantScope::SingleTenant),
        Some(raw) if raw.trim().is_empty() => Ok(TenantScope::SingleTenant),
        Some(raw) => TenantId::new(raw.trim())
            .map(TenantScope::Tenant)
            .map_err(|e| e.to_string()),
    }
}
