//! Leaf menu `component_key` values must be present for page resolution.
//! Binding to `apps/forge-admin/web/src/registry.tsx` is enforced by
//! `scripts/check-admin-frontends.mjs` (+ missing-key fixture in CI).
//! Cross-module surface coverage for inbox / campaign send / SMTP lives in
//! `apps/forge-admin/server/tests/menu_seeds_fixture.rs`.

use forge_module_system::{system_menu_seeds, system_permission_codes, MenuRecord, MenuSurface};
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn menu_record_defaults_keep_runtime_flags_on() {
    let menu = MenuRecord::default();
    assert!(menu.enabled);
    assert!(menu.visible);
    assert!(menu.keep_alive);
    assert!(menu.always_show);
    assert!(!menu.iframe);
    assert!(!menu.fixed_tab);
    assert!(!menu.hide_tab);
    assert!(menu.query_params.is_empty());
}

#[test]
fn every_leaf_menu_has_component_key() {
    let seeds = system_menu_seeds();
    let leaves: Vec<_> = seeds
        .iter()
        .filter(|m| matches!(m.menu_type.as_str(), "menu" | "link"))
        .collect();
    assert!(!leaves.is_empty());
    for menu in &leaves {
        let key = menu
            .component_key
            .as_deref()
            .unwrap_or_else(|| panic!("leaf menu {} missing component_key", menu.id));
        assert!(
            !key.is_empty(),
            "leaf menu {} has empty component_key",
            menu.id
        );
        assert_eq!(
            menu.id.as_str(),
            key,
            "leaf menu id should match component_key for {}",
            menu.id
        );
    }
}

/// Every published permission code must be carried by a non-dir node
/// (page menu or button) so role grants can point at something.
#[test]
fn every_published_code_has_a_node() {
    let codes: BTreeSet<&str> = system_permission_codes()
        .into_iter()
        .filter(|c| *c != "*")
        .collect();
    let seeds = system_menu_seeds();
    let node_rows: Vec<(&str, &str)> = seeds
        .iter()
        .filter(|m| m.menu_type != "dir")
        .filter_map(|m| m.permission.as_deref().map(|p| (p, m.id.as_str())))
        .collect();
    let nodes: BTreeMap<&str, &str> = node_rows.iter().copied().collect();
    assert_eq!(
        nodes.len(),
        node_rows.len(),
        "a permission code is carried by more than one node"
    );
    let missing: Vec<&&str> = codes.iter().filter(|c| !nodes.contains_key(**c)).collect();
    assert!(
        missing.is_empty(),
        "permission codes without menu/button node: {missing:?}"
    );
}

#[test]
fn no_scope_permission_codes_remain() {
    for code in system_permission_codes() {
        assert!(
            !code.ends_with(".scope.all") && !code.ends_with(".scope.dept"),
            "data scope must be role attrs, not a permission code: {code}"
        );
    }
}

#[test]
fn directory_nodes_carry_no_permission() {
    for seed in system_menu_seeds() {
        if seed.menu_type == "dir" {
            assert!(
                seed.permission.is_none(),
                "dir {} carries permission {:?}",
                seed.id,
                seed.permission
            );
        }
    }
}

#[test]
fn button_nodes_are_hidden_and_keyed_by_permission() {
    let buttons: Vec<_> = system_menu_seeds()
        .into_iter()
        .filter(|m| m.menu_type == "button")
        .collect();
    assert!(!buttons.is_empty(), "system module must seed buttons");
    for button in buttons {
        let permission = button
            .permission
            .as_deref()
            .unwrap_or_else(|| panic!("button {} missing permission", button.id));
        assert_eq!(button.id, format!("button:{permission}"));
        assert!(button.parent_id.is_some(), "button {} is orphan", button.id);
        assert!(!button.visible, "button {} must be hidden", button.id);
        assert!(
            !button.keep_alive,
            "button {} must not keep alive",
            button.id
        );
        assert!(
            !button.always_show,
            "button {} must not always show",
            button.id
        );
        assert!(button.path.is_none(), "button {} must not route", button.id);
        assert!(
            button.component_key.is_none(),
            "button {} must not mount a page",
            button.id
        );
    }
}

/// Every button hangs off a routable parent (`dir` or `menu`); a missing parent
/// would leave the grant unreachable from any navigation node.
#[test]
fn every_button_parent_is_a_dir_or_menu() {
    let seeds = system_menu_seeds();
    let types: BTreeMap<&str, &str> = seeds
        .iter()
        .map(|m| (m.id.as_str(), m.menu_type.as_str()))
        .collect();
    for button in seeds.iter().filter(|m| m.menu_type == "button") {
        let parent_id = button
            .parent_id
            .as_deref()
            .unwrap_or_else(|| panic!("button {} is orphan", button.id));
        let parent_type = types
            .get(parent_id)
            .unwrap_or_else(|| panic!("button {} parent {parent_id} does not exist", button.id));
        assert!(
            matches!(*parent_type, "dir" | "menu"),
            "button {} parent {parent_id} is {parent_type}, expected dir|menu",
            button.id
        );
    }
}

/// Reverse direction of [`every_published_code_has_a_node`]: a non-dir node may
/// only carry a published code, and the wildcard is never attached to a node.
#[test]
fn every_node_permission_is_a_published_code() {
    let codes: BTreeSet<&str> = system_permission_codes()
        .into_iter()
        .filter(|c| *c != "*")
        .collect();
    for seed in system_menu_seeds().iter().filter(|m| m.menu_type != "dir") {
        let Some(permission) = seed.permission.as_deref() else {
            continue;
        };
        assert_ne!(
            permission, "*",
            "node {} must not carry the wildcard permission",
            seed.id
        );
        assert!(
            codes.contains(permission),
            "node {} carries unpublished permission {permission}",
            seed.id
        );
    }
}

#[test]
fn required_config_and_monitor_keys_present() {
    let keys: Vec<_> = system_menu_seeds()
        .into_iter()
        .filter_map(|m| m.component_key)
        .collect();
    for required in ["system.dicts", "monitor.server", "monitor.audit"] {
        assert!(
            keys.iter().any(|k| k == required),
            "missing required component_key {required}"
        );
    }
}

#[test]
fn every_system_seed_declares_surface() {
    let seeds = system_menu_seeds();
    assert!(!seeds.is_empty());
    for seed in &seeds {
        assert!(
            seed.surface.is_some(),
            "menu seed {} must declare an explicit surface",
            seed.id
        );
    }
}

#[test]
fn monitor_seeds_are_base_after_dual_scope_isolation() {
    let seeds: BTreeMap<String, MenuSurface> = system_menu_seeds()
        .into_iter()
        .map(|seed| (seed.id, seed.surface.expect("explicit surface")))
        .collect();
    for id in ["monitor.sessions", "monitor.login_logs", "monitor.audit"] {
        assert_eq!(
            seeds.get(id),
            Some(&MenuSurface::Base),
            "{id} must be a base surface visible in both shells"
        );
    }
    for id in [
        "system.users",
        "system.roles",
        "system.depts",
        "system.dicts",
        "profile",
    ] {
        assert_eq!(seeds.get(id), Some(&MenuSurface::Base), "{id}");
    }
}
