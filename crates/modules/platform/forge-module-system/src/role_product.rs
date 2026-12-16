//! Product-derived system roles (role productization).
//!
//! Every product owns one seeded administrator role per identity domain: the
//! deployment domain gets `sys:{product}` and each tenant assigned to the
//! product gets `{tenant}:sys:{product}`. Both roles are pure derivations of
//! the product definition — the menu ceiling is recomputed whenever the
//! product changes, never edited by hand.
//!
//! The ids are the stable primary keys (role *names* may collide and gain a
//! suffix, ids never do).

use crate::app_catalog::{resolve_menu_app_key, AppCatalog};
use crate::catalog::{MenuRecord, RoleRecord, RoleScope};
use crate::product_catalog::{Product, ProductMenuMode};
use crate::role_model::{DataScope, RoleStatus};
use std::collections::{BTreeSet, HashMap};

/// Name suffix of a product's generated administrator role.
pub const SYSTEM_ROLE_NAME_SUFFIX: &str = "管理员";

/// Deterministic id of a product's deployment-domain system role.
pub fn deployment_system_role_id(product_id: &str) -> String {
    format!("sys:{product_id}")
}

/// Deterministic id of a product's tenant-domain system role.
pub fn tenant_system_role_id(tenant_id: &str, product_id: &str) -> String {
    format!("{tenant_id}:sys:{product_id}")
}

/// Menu nodes granted by a product, sorted and free of duplicates.
///
/// - `Explicit`: the configured ids plus their ancestor directories
///   ([`Product::expanded_menu_ids`]), restricted to nodes that exist.
/// - `All`: every menu of the product's applications, resolved through
///   [`resolve_menu_app_key`]. Directories and buttons are included — the role
///   stores the full ceiling, not just navigable leaves.
///
/// `enabled` is not a filter: a disabled node still belongs to the ceiling and
/// grants nothing until it is re-enabled.
pub fn product_menus(product: &Product, apps: &AppCatalog, menus: &[MenuRecord]) -> Vec<String> {
    let by_id: HashMap<String, MenuRecord> = menus
        .iter()
        .map(|menu| (menu.id.clone(), menu.clone()))
        .collect();
    let ids: BTreeSet<String> = match product.menu_mode {
        ProductMenuMode::Explicit => product
            .expanded_menu_ids(&by_id)
            .into_iter()
            .filter(|id| by_id.contains_key(id))
            .collect(),
        ProductMenuMode::All => menus
            .iter()
            .filter(|menu| {
                resolve_menu_app_key(
                    menu.id.as_str(),
                    menu.owner_id.as_deref(),
                    menu.parent_id.as_deref(),
                    &by_id,
                    apps,
                )
                .is_some_and(|app_key| product.apps.iter().any(|app| app == &app_key))
            })
            .map(|menu| menu.id.clone())
            .collect(),
    };
    ids.into_iter().collect()
}

/// Display name of a product's system role: `<title>管理员`.
///
/// Names are not unique per domain, so a collision with an existing name keeps
/// the readable form and appends the stable product id (`<title>管理员 ·
/// <product_id>`). The role id stays the identity either way.
pub fn system_role_display_name<'a>(
    product: &Product,
    taken: impl Iterator<Item = &'a str>,
) -> String {
    let base = format!("{}{SYSTEM_ROLE_NAME_SUFFIX}", product.title);
    let mut taken = taken;
    if !taken.any(|name| name == base) {
        return base;
    }
    format!("{base} · {}", product.id)
}

/// Build the generated administrator role of `product` for one identity domain.
///
/// The role is `system` (recomputed from the product), never `builtin` (the
/// tenant wildcard), active, and scoped to its own records. `tenant_id` is
/// ignored for [`RoleScope::Deployment`]; a tenant role must supply it.
pub fn build_system_role(
    scope: RoleScope,
    tenant_id: Option<&str>,
    product: &Product,
    menus: Vec<String>,
    now: u64,
) -> RoleRecord {
    let (id, tenant_id) = match scope {
        RoleScope::Deployment => (deployment_system_role_id(&product.id), None),
        RoleScope::Tenant => {
            let tenant = tenant_id.unwrap_or_default();
            (
                tenant_system_role_id(tenant, &product.id),
                Some(tenant.to_string()),
            )
        }
    };
    RoleRecord {
        id,
        scope,
        tenant_id,
        source_template_id: None,
        product_id: Some(product.id.clone()),
        system: true,
        name: system_role_display_name(product, std::iter::empty()),
        menu_ids: menus,
        remark: None,
        data_scope: DataScope::SelfOnly,
        dept_ids: Vec::new(),
        status: RoleStatus::Active,
        sort: 0,
        builtin: false,
        created_at: now,
        updated_at: now,
    }
}
