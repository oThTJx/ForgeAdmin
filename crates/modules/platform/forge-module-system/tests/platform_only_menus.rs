//! Menu grantability by surface (design 2026-12-17 §3): the `MenuRecord.surface`
//! column is the sole classification; there is no parallel id blacklist.

use forge_module_system::platform_only_menus::validate_tenant_menu_grants;
use forge_module_system::{system_menu_seeds, MenuRecord, MenuSurface};
use std::collections::BTreeMap;

fn menus() -> Vec<MenuRecord> {
    vec![
        MenuRecord {
            id: "system.users".into(),
            surface: MenuSurface::Base,
            ..Default::default()
        },
        MenuRecord {
            id: "system.tenants".into(),
            surface: MenuSurface::Control,
            ..Default::default()
        },
        MenuRecord {
            id: "biz.mall".into(),
            surface: MenuSurface::Capability,
            ..Default::default()
        },
    ]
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
fn system_base_classification() {
    let seeds: BTreeMap<String, MenuSurface> = system_menu_seeds()
        .into_iter()
        .map(|seed| (seed.id, seed.surface.expect("explicit surface")))
        .collect();
    for id in [
        "system.users",
        "system.roles",
        "system.depts",
        "system.dicts",
        "profile",
        "button:system.user.create",
        "button:system.role.update",
        "button:system.dept.delete",
        "button:system.dict.update",
        "monitor.sessions",
        "monitor.login_logs",
        "monitor.audit",
    ] {
        assert_eq!(seeds.get(id), Some(&MenuSurface::Base), "{id}");
    }
}

// Control-surface seeds only exist in builds that keep `platform-console`; a
// product SKU strips them, so asserting them unconditionally would fail there.
#[cfg(feature = "platform-console")]
#[test]
fn system_control_classification() {
    let seeds: BTreeMap<String, MenuSurface> = system_menu_seeds()
        .into_iter()
        .map(|seed| (seed.id, seed.surface.expect("explicit surface")))
        .collect();
    for id in [
        "dashboard",
        "system.tenants",
        "system.menus",
        "system.products",
        "system.apps",
        "capabilities",
        "button:system.tenant.create",
        "button:system.menu.update",
        "button:system.session.kick",
        "button:system.apikey.manage",
    ] {
        assert_eq!(seeds.get(id), Some(&MenuSurface::Control), "{id}");
    }
}

#[test]
fn tenant_grants_reject_control_surface_menus() {
    let menus = menus();
    let ok = vec!["system.users".to_string(), "biz.mall".to_string()];
    assert!(validate_tenant_menu_grants(&menus, &ok).is_ok());
    let bad = vec!["system.users".to_string(), "system.tenants".to_string()];
    let err = validate_tenant_menu_grants(&menus, &bad).unwrap_err();
    assert!(err.contains("platform_only_menu: system.tenants"), "{err}");
}
