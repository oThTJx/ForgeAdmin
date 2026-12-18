//! Boot-time product bootstrap: the single-tenant assignment and built-in Owner
//! role rows.
//!
//! Runs on **every** boot after the seeds: single mode aligns the reserved
//! `default` tenant to the catalog, and every tenant is ensured an Owner role
//! row (runtime-computed ceilings; no per-product system roles exist). Idempotent
//! — an unchanged deployment writes nothing.

use crate::config::TenantMode;
use forge_auth::UserDirectory;
use forge_kernel::core::SessionInvalidation;
use forge_module_system::{AppCatalog, CatalogStore, HostedFeatures, ProductCatalog};

#[allow(dead_code)]
pub(crate) struct ProductBootstrapInput<'a> {
    pub tenant_mode: TenantMode,
    pub catalog: &'a dyn CatalogStore,
    pub users: &'a dyn UserDirectory,
    pub invalidation: &'a dyn SessionInvalidation,
    pub apps: &'a AppCatalog,
    pub hosted: &'a HostedFeatures,
    /// Boot snapshot: the catalog the seeded products and every assignment are
    /// derived from.
    pub products: &'a ProductCatalog,
}

/// Derive the boot product state and return the number of system roles written
/// (`0` on a boot whose content is already materialized).
pub(crate) async fn run(input: ProductBootstrapInput<'_>) -> Result<usize, String> {
    let ProductBootstrapInput {
        tenant_mode,
        catalog,
        products,
        ..
    } = input;
    if tenant_mode == TenantMode::Single {
        forge_module_system::tenant_provision::align_single_tenant_products(
            catalog,
            forge_module_system::tenant_provision::single_tenant_product_ids(products),
        )
        .await?;
    }
    let mut written = 0;
    for tenant in catalog.list_tenants().await? {
        let id = forge_module_system::owner_role_id(&tenant.id);
        if catalog.get_role(tenant.id.clone(), id).await?.is_none() {
            forge_module_system::ensure_owner_role(catalog, &tenant.id).await?;
            written += 1;
        }
    }
    Ok(written)
}

#[cfg(test)]
#[path = "tests/product_bootstrap.rs"]
mod tests;
