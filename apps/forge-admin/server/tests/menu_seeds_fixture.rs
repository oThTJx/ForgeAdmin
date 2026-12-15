//! Host-aggregated menu seed contract (unique ids + Iconify icons).

use forge_admin_server::catalog;
use forge_admin_server::wiring::menu_app_validate::{
    validate_app_menu_roots, validate_hosted_menu_mounts,
};
use forge_admin_server::wiring::menu_seeds_fixture::active_menu_seed_fixture;
use std::collections::BTreeSet;

#[test]
fn host_aggregated_menu_seeds_have_unique_ids_and_icons() {
    let seeds = active_menu_seed_fixture();
    assert!(!seeds.is_empty());
    let ids: BTreeSet<_> = seeds.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids.len(), seeds.len(), "duplicate menu seed ids");
    // Icons are navigation metadata: pages and links always render one, a dir may
    // go without only while it is hidden, and buttons are grant-only so they are
    // exempt (hidden grant parents live under the dir rule).
    for seed in seeds.iter() {
        let has_icon = seed.icon.as_deref().is_some_and(|icon| !icon.is_empty());
        match seed.menu_type.as_str() {
            "button" => {}
            "menu" | "link" => assert!(has_icon, "navigable menu seed {} missing icon", seed.id),
            "dir" => assert!(
                has_icon || !seed.visible,
                "visible dir seed {} missing icon",
                seed.id
            ),
            // Mirrors the `forge_menus_type_check` constraint.
            other => panic!("menu seed {} has unknown menu_type {other}", seed.id),
        }
    }
}

#[test]
fn host_menu_seeds_use_app_roots_and_r8() {
    let seeds = active_menu_seed_fixture();
    assert!(seeds.iter().all(|m| m.id != "business"));
    let roots: BTreeSet<_> = seeds
        .iter()
        .filter(|m| m.parent_id.is_none())
        .map(|m| m.id.as_str())
        .collect();
    for root in &roots {
        assert!(root.starts_with("forge.app."), "non-app root: {root}");
    }
    assert!(roots.contains("forge.app.platform"));
    #[cfg(feature = "module-mall")]
    assert!(roots.contains("forge.app.mall"));
    #[cfg(feature = "module-cms")]
    assert!(roots.contains("forge.app.cms"));
    #[cfg(feature = "crm")]
    {
        assert!(roots.contains("forge.app.crm"));
        assert!(
            seeds.iter().any(|m| m.id == "biz.crm.workbench"),
            "CRM workbench seed missing"
        );
    }
    #[cfg(feature = "module-distribution")]
    {
        let dist = seeds
            .iter()
            .find(|m| m.id == "biz.distribution")
            .expect("distribution menu");
        assert_eq!(dist.parent_id.as_deref(), Some("forge.app.mall"));
    }
    validate_app_menu_roots(&seeds).expect("app roots");
    validate_hosted_menu_mounts(&seeds, catalog::describe).expect("R8 mounts");
}
