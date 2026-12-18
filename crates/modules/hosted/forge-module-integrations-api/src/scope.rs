use serde::{Deserialize, Serialize};

/// Explicit configuration scope of an integration record.
///
/// Callers pass this to the catalog; the catalog never infers it from ambient
/// task-local state, so a product shell cannot silently read tenant rows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum IntegrationScope {
    Deployment,
    Tenant {
        tenant_id: String,
    },
    TenantProduct {
        tenant_id: String,
        tenant_product_id: String,
    },
}

impl IntegrationScope {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Deployment => "deployment",
            Self::Tenant { .. } => "tenant",
            Self::TenantProduct { .. } => "tenant_product",
        }
    }

    pub fn tenant_id(&self) -> Option<&str> {
        match self {
            Self::Deployment => None,
            Self::Tenant { tenant_id } | Self::TenantProduct { tenant_id, .. } => {
                Some(tenant_id.as_str())
            }
        }
    }

    pub fn tenant_product_id(&self) -> Option<&str> {
        match self {
            Self::TenantProduct {
                tenant_product_id, ..
            } => Some(tenant_product_id.as_str()),
            _ => None,
        }
    }
}
