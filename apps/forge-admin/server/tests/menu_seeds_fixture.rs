//! Host-aggregated menu seed contract (unique ids + Iconify icons).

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
