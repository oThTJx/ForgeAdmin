//! Explicit connection data scope (design 2026-12-18 tenant-product scoping).
//!
//! Deployment rows are the platform's own AI configuration (`tenant_id NULL`,
//! `tenant_product_id NULL`). Tenant rows are explicit tenant-level shared
//! connections pinned to one tenant (`tenant_product_id NULL`). TenantProduct
//! rows belong to a stable product instance (`tenant_id` + `tenant_product_id`).
//! Every store/route operation takes an explicit scope — there is no cross-scope
//! fallback between deployment, tenant and tenant_product (and the
//! bootstrap/default seed is a separate deployment seed).

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ConnectionScope {
    Deployment,
    Tenant(String),
    TenantProduct {
        tenant_id: String,
        tenant_product_id: String,
    },
}

impl ConnectionScope {
    pub const fn deployment() -> Self {
        Self::Deployment
    }

    pub fn tenant(tenant_id: impl Into<String>) -> Result<Self, String> {
        let tenant_id = tenant_id.into();
        let trimmed = tenant_id.trim();
        if trimmed.is_empty() {
            return Err("connection scope tenant requires tenant_id".into());
        }
        Ok(Self::Tenant(trimmed.to_string()))
    }

    pub fn tenant_product(
        tenant_id: impl Into<String>,
        tenant_product_id: impl Into<String>,
    ) -> Result<Self, String> {
        let tenant_id = tenant_id.into();
        let tenant_id = tenant_id.trim();
        if tenant_id.is_empty() {
            return Err("connection scope tenant_product requires tenant_id".into());
        }
        let tenant_product_id = tenant_product_id.into();
        let tenant_product_id = tenant_product_id.trim();
        if tenant_product_id.is_empty() {
            return Err("connection scope tenant_product requires tenant_product_id".into());
        }
        Ok(Self::TenantProduct {
            tenant_id: tenant_id.to_string(),
            tenant_product_id: tenant_product_id.to_string(),
        })
    }

    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Deployment => "deployment",
            Self::Tenant(_) => "tenant",
            Self::TenantProduct { .. } => "tenant_product",
        }
    }

    pub fn tenant_id(&self) -> Option<&str> {
        match self {
            Self::Deployment => None,
            Self::Tenant(tenant) => Some(tenant.as_str()),
            Self::TenantProduct { tenant_id, .. } => Some(tenant_id.as_str()),
        }
    }

    pub fn tenant_product_id(&self) -> Option<&str> {
        match self {
            Self::Deployment | Self::Tenant(_) => None,
            Self::TenantProduct {
                tenant_product_id, ..
            } => Some(tenant_product_id.as_str()),
        }
    }
}
