//! Leaf menu `component_key` values must be present for page resolution.
//! Binding to `apps/forge-admin/web/src/registry.tsx` is enforced by
//! `scripts/check-admin-frontends.mjs` (+ missing-key fixture in CI).

use forge_module_system::{system_menu_seeds, MenuRecord};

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
    let leaves: Vec<_> = seeds.iter().filter(|m| m.menu_type != "dir").collect();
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

#[test]
fn required_config_and_monitor_keys_present() {
    let keys: Vec<_> = system_menu_seeds()
        .into_iter()
        .filter_map(|m| m.component_key)
        .collect();
    for required in [
        "system.dicts",
        "system.params",
        "monitor.server",
        "monitor.audit",
    ] {
        assert!(
            keys.iter().any(|k| k == required),
            "missing required component_key {required}"
        );
    }
}
