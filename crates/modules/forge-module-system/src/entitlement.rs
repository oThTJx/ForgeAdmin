//! Tenant product entitlement helpers (ADR-030 §4 / Plan B).

use crate::app_catalog::AppCatalog;
use crate::product_catalog::ProductCatalog;
use crate::tenant::TenantScope;
use std::collections::BTreeSet;

/// Apps entitled for the effective tenant under the current deploy scope.
pub fn entitled_app_keys(
    products: &ProductCatalog,
    scope: &TenantScope,
    tenant_product: Option<&str>,
    apps: &AppCatalog,
) -> BTreeSet<String> {
    products.entitled(tenant_product, scope, apps)
}
