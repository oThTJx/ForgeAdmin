//! Pure shell-scope RBAC formulas (design 2026-12-17 §4.1).
//!
//! `expand` is used **only** for ceilings (and display ancestors). Role grants
//! are never descendant-expanded: a role that grants a page does not grant its
//! buttons.

use crate::catalog::MenuRecord;
use crate::MenuSurface;
use std::collections::{BTreeSet, HashMap};

/// Shell whose menu ceiling is being computed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellScope {
    Control,
    TenantBase,
    Product,
}

/// `expand(ids) = ids ∪ descendants ∪ navigation ancestors`.
///
/// Descendants follow the seed's own surface, so a control-only button under a
/// base page never enters the base ceiling while it still enters the control
/// ceiling through its own surface. Ancestors are structural and always kept.
pub fn expand(menu_ids: &[String], menus: &[MenuRecord]) -> BTreeSet<String> {
    let by_id: HashMap<&str, &MenuRecord> =
        menus.iter().map(|menu| (menu.id.as_str(), menu)).collect();
    let mut children: HashMap<&str, Vec<&MenuRecord>> = HashMap::new();
    for menu in menus {
        if let Some(parent) = menu.parent_id.as_deref() {
            if by_id.contains_key(parent) {
                children.entry(parent).or_default().push(menu);
            }
        }
    }

    let mut out: BTreeSet<String> = BTreeSet::new();
    for seed in menu_ids {
        let Some(root) = by_id.get(seed.as_str()).copied() else {
            continue;
        };
        let mut stack: Vec<&str> = vec![root.id.as_str()];
        while let Some(id) = stack.pop() {
            if !out.insert(id.to_string()) {
                continue;
            }
            if let Some(children) = children.get(id) {
                for child in children {
                    if child.surface == root.surface {
                        stack.push(child.id.as_str());
                    }
                }
            }
        }
    }

    // Navigation ancestors are structural: add the parent chain without
    // traversing siblings or children of the ancestor.
    let descendants: Vec<String> = out.iter().cloned().collect();
    for id in descendants {
        let mut cursor = by_id.get(id.as_str()).copied();
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        while let Some(node) = cursor {
            let Some(parent_id) = node.parent_id.as_deref() else {
                break;
            };
            if !seen.insert(parent_id) {
                break;
            }
            let Some(parent) = by_id.get(parent_id).copied() else {
                break;
            };
            out.insert(parent.id.clone());
            cursor = Some(parent);
        }
    }
    out
}

/// `ceiling(scope)`:
/// - control: `expand(base) ∪ expand(control)`
/// - tenant_base: `expand(base)`
/// - product: `expand(base) ∪ expand(capability_menu_ids)`
pub fn ceiling(
    scope: ShellScope,
    menus: &[MenuRecord],
    capability_menu_ids: &[String],
) -> BTreeSet<String> {
    let ids_of = |surface: MenuSurface| -> Vec<String> {
        menus
            .iter()
            .filter(|menu| menu.surface == surface)
            .map(|menu| menu.id.clone())
            .collect()
    };
    let mut out = expand(&ids_of(MenuSurface::Base), menus);
    match scope {
        ShellScope::Control => {
            out.extend(expand(&ids_of(MenuSurface::Control), menus));
        }
        ShellScope::TenantBase => {}
        ShellScope::Product => {
            out.extend(expand(capability_menu_ids, menus));
        }
    }
    out
}

/// `effective_menus = if is_owner { ceiling } else { role_grants_raw ∩ ceiling }`.
pub fn effective_menus(
    role_grants_raw: &[String],
    is_owner: bool,
    ceiling: &BTreeSet<String>,
) -> BTreeSet<String> {
    if is_owner {
        return ceiling.clone();
    }
    role_grants_raw
        .iter()
        .filter(|id| ceiling.contains(id.as_str()))
        .cloned()
        .collect()
}

/// Permissions implied by an already-effective menu set (button/page codes).
pub fn effective_permissions(
    effective_menus: &BTreeSet<String>,
    menus: &[MenuRecord],
) -> BTreeSet<String> {
    menus
        .iter()
        .filter(|menu| effective_menus.contains(menu.id.as_str()))
        .filter(|menu| menu.menu_type != "dir")
        .filter_map(|menu| menu.permission.clone())
        .collect()
}

/// `can_enter(P) = is_owner OR (role_grants_raw ∩ expand(capability_menu_ids(P))) non-empty`.
pub fn can_enter(
    role_grants_raw: &[String],
    is_owner: bool,
    capability_menu_ids: &[String],
    menus: &[MenuRecord],
) -> bool {
    if is_owner {
        return true;
    }
    let expanded = expand(capability_menu_ids, menus);
    role_grants_raw
        .iter()
        .any(|id| expanded.contains(id.as_str()))
}

/// Structural subtree of `root_id` (the node itself + every descendant by
/// `parent_id`), ignoring surface. Used when a menu leaves the grantable set
/// (e.g. surface → control) so products/roles drop the whole branch.
pub fn structural_subtree(root_id: &str, menus: &[MenuRecord]) -> BTreeSet<String> {
    let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
    for menu in menus {
        if let Some(parent) = menu.parent_id.as_deref() {
            children.entry(parent).or_default().push(menu.id.as_str());
        }
    }
    let mut out = BTreeSet::new();
    let mut stack = vec![root_id];
    while let Some(id) = stack.pop() {
        if !out.insert(id.to_string()) {
            continue;
        }
        if let Some(kids) = children.get(id) {
            stack.extend(kids.iter().copied());
        }
    }
    out
}

/// Drop every id in `drop` from `ids` (order-preserving).
pub fn strip_menu_ids(ids: &[String], drop: &BTreeSet<String>) -> Vec<String> {
    ids.iter()
        .filter(|id| !drop.contains(id.as_str()))
        .cloned()
        .collect()
}

/// Union ceiling of every tenant role for a tenant owning `product_ids`:
/// `expand(base) ∪ ⋃ expand(capability_menu_ids(product))`.
pub fn tenant_role_ceiling(
    product_ids: &[String],
    products: &crate::product_catalog::ProductCatalog,
    menus: &[MenuRecord],
) -> BTreeSet<String> {
    let mut out = ceiling(ShellScope::TenantBase, menus, &[]);
    for product_id in product_ids {
        if let Some(product) = products.get(product_id) {
            out.extend(expand(&product.capability_menu_ids, menus));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu(
        id: &str,
        parent: Option<&str>,
        menu_type: &str,
        surface: MenuSurface,
        permission: Option<&str>,
    ) -> MenuRecord {
        MenuRecord {
            id: id.into(),
            parent_id: parent.map(str::to_string),
            title: id.into(),
            menu_type: menu_type.into(),
            permission: permission.map(str::to_string),
            surface,
            ..Default::default()
        }
    }

    fn fixture() -> Vec<MenuRecord> {
        use MenuSurface::*;
        vec![
            menu("system", None, "dir", Base, None),
            menu(
                "system.users",
                Some("system"),
                "menu",
                Base,
                Some("system.user.access"),
            ),
            menu(
                "button:system.user.create",
                Some("system.users"),
                "button",
                Base,
                Some("system.user.create"),
            ),
            menu(
                "button:platform.users.invite",
                Some("system.users"),
                "button",
                Control,
                Some("platform.users.invite"),
            ),
            menu(
                "system.tenants",
                Some("system"),
                "menu",
                Control,
                Some("system.tenant.access"),
            ),
            menu(
                "button:system.tenant.create",
                Some("system.tenants"),
                "button",
                Control,
                Some("system.tenant.create"),
            ),
            menu("ops", None, "dir", Base, None),
            menu("ops.messaging", Some("ops"), "dir", Base, None),
            menu(
                "ops.messaging.inbox",
                Some("ops.messaging"),
                "menu",
                Base,
                Some("messaging.inbox.read"),
            ),
            menu(
                "ops.messaging.campaigns",
                Some("biz.mall"),
                "menu",
                Capability,
                Some("messaging.campaign.read"),
            ),
            menu(
                "button:messaging.campaign.send",
                Some("ops.messaging.campaigns"),
                "button",
                Capability,
                Some("messaging.campaign.send"),
            ),
            menu("biz.mall", None, "dir", Capability, None),
            menu(
                "biz.mall.orders",
                Some("biz.mall"),
                "menu",
                Capability,
                Some("mall.access"),
            ),
            menu(
                "button:mall.order.refund",
                Some("biz.mall.orders"),
                "button",
                Capability,
                Some("mall.order.refund"),
            ),
            menu(
                "biz.crm.customers",
                None,
                "menu",
                Capability,
                Some("crm.access"),
            ),
        ]
    }

    fn ids(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn tenant_rbac_expand_includes_descendants_and_ancestors() {
        let menus = fixture();
        let expanded = expand(&ids(&["system.users", "biz.mall.orders"]), &menus);
        assert!(expanded.contains("system"), "{expanded:?}");
        assert!(expanded.contains("system.users"), "{expanded:?}");
        assert!(
            expanded.contains("button:system.user.create"),
            "{expanded:?}"
        );
        // A control-only child button is not a base descendant.
        assert!(
            !expanded.contains("button:platform.users.invite"),
            "{expanded:?}"
        );
        assert!(expanded.contains("biz.mall"), "{expanded:?}");
        assert!(expanded.contains("biz.mall.orders"), "{expanded:?}");
        assert!(
            expanded.contains("button:mall.order.refund"),
            "{expanded:?}"
        );
        // Sibling menus/other products never enter.
        assert!(!expanded.contains("system.tenants"), "{expanded:?}");
        assert!(!expanded.contains("biz.crm.customers"), "{expanded:?}");
        assert!(
            !expanded.contains("ops.messaging.campaigns"),
            "{expanded:?}"
        );
    }

    #[test]
    fn tenant_rbac_ceiling_control_includes_base_and_control_not_capability() {
        let menus = fixture();
        let ceiling = ceiling(ShellScope::Control, &menus, &[]);
        assert!(ceiling.contains("system.users"));
        assert!(ceiling.contains("button:system.user.create"));
        assert!(ceiling.contains("button:platform.users.invite"));
        assert!(ceiling.contains("system.tenants"));
        assert!(ceiling.contains("ops.messaging.inbox"));
        assert!(!ceiling.contains("ops.messaging.campaigns"));
        assert!(!ceiling.contains("biz.mall"));
        assert!(!ceiling.contains("button:messaging.campaign.send"));
    }

    #[test]
    fn tenant_rbac_ceiling_tenant_base_excludes_control_and_capability() {
        let menus = fixture();
        let ceiling = ceiling(ShellScope::TenantBase, &menus, &[]);
        assert!(ceiling.contains("system"));
        assert!(ceiling.contains("system.users"));
        assert!(ceiling.contains("button:system.user.create"));
        assert!(ceiling.contains("ops.messaging.inbox"));
        assert!(!ceiling.contains("button:platform.users.invite"));
        assert!(!ceiling.contains("system.tenants"));
        assert!(!ceiling.contains("ops.messaging.campaigns"));
        assert!(!ceiling.contains("biz.mall"));
    }

    #[test]
    fn tenant_rbac_ceiling_product_only_adds_selected_capability() {
        let menus = fixture();
        let ceiling = ceiling(
            ShellScope::Product,
            &menus,
            &ids(&["biz.mall.orders", "ops.messaging.campaigns"]),
        );
        assert!(ceiling.contains("system.users"));
        assert!(ceiling.contains("biz.mall"));
        assert!(ceiling.contains("biz.mall.orders"));
        assert!(ceiling.contains("button:mall.order.refund"));
        assert!(ceiling.contains("ops.messaging.campaigns"));
        assert!(ceiling.contains("button:messaging.campaign.send"));
        assert!(!ceiling.contains("biz.crm.customers"));
        assert!(!ceiling.contains("system.tenants"));
    }

    #[test]
    fn tenant_rbac_effective_menus_intersects_raw_grants_without_descendant_expand() {
        let menus = fixture();
        let ceiling = ceiling(ShellScope::TenantBase, &menus, &[]);
        // Role grants the page only, not its button: the button API stays denied.
        let effective = effective_menus(&ids(&["system.users"]), false, &ceiling);
        assert!(effective.contains("system.users"));
        assert!(!effective.contains("button:system.user.create"));
        let permissions = effective_permissions(&effective, &menus);
        assert!(permissions.contains("system.user.access"));
        assert!(!permissions.contains("system.user.create"));

        // Grants outside the ceiling are dropped.
        let effective = effective_menus(&ids(&["system.users", "system.tenants"]), false, &ceiling);
        assert!(!effective.contains("system.tenants"));
    }

    #[test]
    fn tenant_rbac_owner_gets_ceiling_but_not_other_products() {
        let menus = fixture();
        let ceiling = ceiling(ShellScope::Product, &menus, &ids(&["biz.mall.orders"]));
        let effective = effective_menus(&[], true, &ceiling);
        assert_eq!(effective, ceiling);
        assert!(effective.contains("system.users"));
        assert!(effective.contains("button:mall.order.refund"));
        assert!(!effective.contains("biz.crm.customers"));
        assert!(!effective.contains("system.tenants"));
        assert!(!effective.contains("ops.messaging.campaigns"));
    }

    #[test]
    fn tenant_rbac_structural_subtree_ignores_surface() {
        let menus = fixture();
        let drop = structural_subtree("system.users", &menus);
        assert!(drop.contains("system.users"));
        assert!(drop.contains("button:system.user.create"));
        // Control-only button under a base page still leaves with the subtree.
        assert!(drop.contains("button:platform.users.invite"));
        assert!(!drop.contains("system"));
        assert!(!drop.contains("system.tenants"));
        assert_eq!(
            strip_menu_ids(
                &ids(&[
                    "system.users",
                    "button:system.user.create",
                    "system.tenants",
                ]),
                &drop,
            ),
            ids(&["system.tenants"])
        );
    }

    #[test]
    fn tenant_rbac_can_enter_uses_raw_grants_intersection() {
        let menus = fixture();
        let cap = ids(&["biz.mall.orders"]);
        assert!(!can_enter(&ids(&["system.users"]), false, &cap, &menus));
        assert!(can_enter(&ids(&["biz.mall.orders"]), false, &cap, &menus));
        assert!(can_enter(
            &ids(&["button:mall.order.refund"]),
            false,
            &cap,
            &menus
        ));
        // Base-only grants never enter a product.
        assert!(!can_enter(&ids(&["system.users"]), false, &[], &menus));
        assert!(can_enter(&[], true, &cap, &menus));
    }
}
