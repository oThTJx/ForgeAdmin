//! Boot-time product bootstrap: the single-tenant assignment and the
//! product-derived system roles.
//!
//! Runs on **every** boot, after the seeds and after the "catalog is never
//! empty" gate (`host::require_product_catalog`), so there is always at least one
//! product to derive and the menu ceiling is built from the seeded menus.
//!
//! Two derivations, both idempotent — an unchanged deployment writes nothing at
//! all (no `updated_at` bump, no holder resync), so a second boot is a no-op:
//!
//! 1. **single mode**: the reserved `default` tenant holds the whole catalog
//!    (`tenant_provision::align_single_tenant_products`). The row is created when
//!    absent (a boot without seeds still comes up entitled) and left untouched
//!    otherwise.
//! 2. **every catalog product** derives its system roles
//!    (`role_product::sync_product_system_roles`): the deployment role
//!    `sys:{product}` always, and `{tenant}:sys:{product}` for every tenant the
//!    product is assigned to — in single mode that is `default`, which step 1
//!    just aligned.
//!
//! 3. **orphan sweep** (`role_product::delete_orphan_product_roles`): a role
//!    naming a product the catalog no longer has is deleted, holders stripped
//!    first. It repairs the non-transactional product delete (row first, role
//!    cascade second) and deletes nothing on a clean deployment.
//!
//! Multi mode derives the same deployment roles and the tenant roles of tenants
//! already assigned to a product, but never changes an assignment: there,
//! assignments are operator data.

use crate::config::TenantMode;
use forge_auth::UserDirectory;
use forge_kernel::core::SessionInvalidation;
use forge_module_system::{AppCatalog, CatalogStore, HostedFeatures, ProductCatalog};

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
        users,
        invalidation,
        apps,
        hosted,
        products,
    } = input;
    if tenant_mode == TenantMode::Single {
        // The reserved tenant precedes the tenant-domain role derivation: the
        // tenant system roles of step 2 are derived from this assignment.
        forge_module_system::tenant_provision::align_single_tenant_products(
            catalog,
            forge_module_system::tenant_provision::single_tenant_product_ids(products),
        )
        .await?;
    }
    let mut written = 0;
    for product in products.entries() {
        written += forge_module_system::role_product::sync_product_system_roles(
            catalog,
            users,
            invalidation,
            apps,
            hosted,
            product,
        )
        .await?;
    }
    // Repair window of the product delete: the product row and its role cascade
    // are two writes, so a failure between them leaves roles naming a product
    // the catalog no longer has. The loop above walks catalog products only and
    // would never visit such a row again; the sweep deletes it with the delete
    // path's holder semantics. Idempotent — a clean deployment sweeps nothing.
    forge_module_system::role_product::delete_orphan_product_roles(
        catalog,
        users,
        invalidation,
        products,
    )
    .await?;
    Ok(written)
}

#[cfg(test)]
#[path = "tests/product_bootstrap.rs"]
mod tests;
