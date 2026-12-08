//! Host-aggregated menu seed contract (unique ids + Iconify icons).

use forge_admin_server::wiring::menu_seeds_fixture::active_menu_seed_fixture;
use std::collections::BTreeSet;

#[test]
fn host_aggregated_menu_seeds_have_unique_ids_and_icons() {
    let seeds = active_menu_seed_fixture();
    assert!(!seeds.is_empty());
    let ids: BTreeSet<_> = seeds.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids.len(), seeds.len(), "duplicate menu seed ids");
    assert!(seeds
        .iter()
        .all(|seed| seed.icon.as_deref().is_some_and(|i| !i.is_empty())));
}
