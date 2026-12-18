//! Explicit payment configuration scope (design 2026-12-18 tenant-product scoping).
//!
//! Configuration tables (`payment_bindings` / `payment_methods`) are three-layer:
//! `deployment (Platform) | tenant | tenant_product`. Every store operation takes
//! an explicit scope — there is no cross-scope fallback.

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PaymentConfigScope {
    Deployment,
    Tenant(String),
    TenantProduct {
        tenant_id: String,
        tenant_product_id: String,
    },
}

impl PaymentConfigScope {
    pub const fn deployment() -> Self {
        Self::Deployment
    }

    pub fn tenant(tenant_id: impl Into<String>) -> Result<Self, String> {
        let tenant_id = tenant_id.into();
        let trimmed = tenant_id.trim();
        if trimmed.is_empty() {
            return Err("payment config scope tenant requires tenant_id".into());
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
            return Err("payment config scope tenant_product requires tenant_id".into());
        }
        let tenant_product_id = tenant_product_id.into();
        let tenant_product_id = tenant_product_id.trim();
        if tenant_product_id.is_empty() {
            return Err("payment config scope tenant_product requires tenant_product_id".into());
        }
        Ok(Self::TenantProduct {
            tenant_id: tenant_id.to_string(),
            tenant_product_id: tenant_product_id.to_string(),
        })
    }

    /// Map scope columns to an explicit scope. An empty tenant is the
    /// deployment (platform) layer; a product instance column requires a tenant
    /// and is rejected without one, so a caller can never relax a product scope
    /// into a tenant or deployment read.
    pub fn from_columns(tenant_id: &str, tenant_product_id: Option<&str>) -> Result<Self, String> {
        let tenant = tenant_id.trim();
        let product = tenant_product_id.map(str::trim).filter(|id| !id.is_empty());
        match (tenant.is_empty(), product) {
            (true, Some(_)) => Err("payment config scope tenant_product requires tenant_id".into()),
            (true, None) => Ok(Self::deployment()),
            (false, Some(product)) => Self::tenant_product(tenant, product),
            (false, None) => Self::tenant(tenant),
        }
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

    /// Tenant key stored on binding/method records (`""` for deployment).
    pub fn record_tenant_id(&self) -> &str {
        match self {
            Self::Deployment => "",
            Self::Tenant(tenant) => tenant.as_str(),
            Self::TenantProduct { tenant_id, .. } => tenant_id.as_str(),
        }
    }

    /// Records must belong to the exact scope tenant (deployment uses `""`).
    pub fn validate_record_tenant(&self, tenant_id: &str) -> Result<(), String> {
        if tenant_id != self.record_tenant_id() {
            return Err("record tenant does not match config scope".into());
        }
        Ok(())
    }
}
