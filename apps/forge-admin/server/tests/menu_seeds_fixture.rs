//! Host-aggregated menu seed contract (unique ids + Iconify icons).

use forge_admin_server::catalog;
use forge_admin_server::wiring::menu_app_validate::{
    validate_hosted_menu_mounts, validate_menu_app_domains, validate_menu_seed_ids,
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
fn host_menu_seeds_are_flat_and_domain_valid() {
    let seeds = active_menu_seed_fixture();
    assert!(seeds.iter().all(|m| m.id != "business"));
    assert!(seeds
        .iter()
        .all(|m| !m.id.starts_with("forge.app.")), "forge.app.* menu ids banned");
    let roots: BTreeSet<_> = seeds
        .iter()
        .filter(|m| m.parent_id.is_none())
        .map(|m| m.id.as_str())
        .collect();
    assert!(roots.contains("dashboard"));
    #[cfg(feature = "module-mall")]
    assert!(roots.contains("biz.mall"));
    #[cfg(feature = "module-cms")]
    assert!(roots.contains("content.cms"));
    #[cfg(feature = "crm")]
    {
        assert!(roots.contains("biz.crm.workbench") || roots.contains("biz.crm"));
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
        assert!(dist.parent_id.is_none());
    }
    #[cfg(feature = "member")]
    {
        let member = seeds.iter().find(|m| m.id == "member").expect("member");
        assert!(member.parent_id.is_none());
        assert_eq!(member.sort, 22);
    }
    validate_menu_seed_ids(&seeds).expect("seed ids");
    validate_hosted_menu_mounts(&seeds, catalog::describe).expect("R8 mounts");
    validate_menu_app_domains(&seeds, catalog::describe).expect("app domains");
}
