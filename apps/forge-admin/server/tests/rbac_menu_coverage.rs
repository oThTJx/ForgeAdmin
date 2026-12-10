//! Cross-module coverage: every published business permission code has a
//! menu/button node, and directories carry no permission code.
//!
//! Optional modules are trimmed by Cargo features, so the coverage gate only
//! runs when every contributing module is compiled in (`--all-features` in CI).
#![cfg(all(
    feature = "orders",
    feature = "crm",
    feature = "member",
    feature = "module-mall",
    feature = "module-distribution",
    feature = "module-affiliate",
    feature = "module-case-analysis",
    feature = "module-assistant",
    feature = "module-ai",
    feature = "module-payment"
))]

use forge_admin_runtime::MenuSeed;
use std::collections::{BTreeMap, BTreeSet};

/// Codes published by the host wiring rather than by a Module: the durable-run
/// catalogue lives in `wiring::runs_contrib` (feature `agent-run`), while the
/// case-analysis Module only hangs its menu node on it.
const HOST_OWNED_CODES: &[&str] = &["runs.create", "runs.review"];

/// Normalize any module accessor (`Vec<&str>` or `Vec<String>`) into `Vec<String>`.
fn codes<I, S>(items: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    items.into_iter().map(Into::into).collect()
}

fn all_codes() -> Vec<String> {
    let mut v = Vec::new();
    v.extend(codes(forge_module_orders::contributed_permission_codes()));
    v.extend(codes(forge_module_crm::contributed_permission_codes()));
    v.extend(codes(forge_module_member::contributed_permission_codes()));
    v.extend(codes(forge_module_mall::contributed_permission_codes()));
    v.extend(codes(
        forge_module_distribution::contributed_permission_codes(),
    ));
    v.extend(codes(forge_module_affiliate::contributed_permission_codes()));
    v.extend(codes(
        forge_module_case_analysis::contributed_permission_codes(),
    ));
    v.extend(codes(forge_module_ai::contributed_permission_codes()));
    v.extend(codes(forge_module_assistant::contributed_permission_codes()));
    v.extend(codes(forge_module_task::contributed_permission_codes()));
    v.extend(codes(forge_module_storage::contributed_permission_codes()));
    v.extend(codes(forge_module_messaging::contributed_permission_codes()));
    v.extend(codes(
        forge_module_integrations::contributed_permission_codes(),
    ));
    v.extend(codes(forge_module_payment::contributed_permission_codes()));
    v
}

fn all_seeds() -> Vec<MenuSeed> {
    let mut v = Vec::new();
    v.extend(forge_module_orders::contributed_menu_seeds());
    v.extend(forge_module_crm::contributed_menu_seeds());
    v.extend(forge_module_member::contributed_menu_seeds());
    v.extend(forge_module_mall::contributed_menu_seeds());
    v.extend(forge_module_distribution::contributed_menu_seeds());
    v.extend(forge_module_affiliate::contributed_menu_seeds());
    v.extend(forge_module_case_analysis::contributed_menu_seeds());
    v.extend(forge_module_ai::contributed_menu_seeds());
    v.extend(forge_module_assistant::contributed_menu_seeds(true));
    v.extend(forge_module_task::contributed_menu_seeds());
    v.extend(forge_module_storage::contributed_menu_seeds());
    v.extend(forge_module_messaging::contributed_menu_seeds());
    v.extend(forge_module_integrations::contributed_menu_seeds());
    v.extend(forge_module_payment::contributed_menu_seeds());
    v
}

#[test]
fn every_business_permission_has_a_node() {
    let codes: BTreeSet<String> = all_codes().into_iter().filter(|c| c != "*").collect();
    let nodes: BTreeSet<String> = all_seeds()
        .iter()
        .filter(|m| m.menu_type != "dir")
        .filter_map(|m| m.permission.clone())
        .collect();
    let missing: Vec<&String> = codes.difference(&nodes).collect();
    assert!(missing.is_empty(), "missing nodes: {missing:?}");
}

#[test]
fn every_node_permission_is_a_published_code() {
    let published: BTreeSet<String> = all_codes().into_iter().collect();
    let orphans: Vec<String> = all_seeds()
        .iter()
        .filter(|m| m.menu_type != "dir")
        .filter_map(|m| m.permission.clone())
        .filter(|code| !published.contains(code))
        .filter(|code| !HOST_OWNED_CODES.contains(&code.as_str()))
        .collect();
    assert!(orphans.is_empty(), "unpublished node codes: {orphans:?}");
}

#[test]
fn business_directories_carry_no_permission() {
    for seed in all_seeds() {
        if seed.menu_type == "dir" {
            assert!(
                seed.permission.is_none(),
                "dir {} carries permission",
                seed.id
            );
        }
    }
}

#[test]
fn every_button_parent_is_a_directory_or_menu() {
    let seeds = all_seeds();
    let by_id: BTreeMap<&str, &MenuSeed> = seeds.iter().map(|m| (m.id.as_str(), m)).collect();
    for seed in seeds.iter().filter(|m| m.menu_type == "button") {
        let parent_id = seed
            .parent_id
            .as_deref()
            .unwrap_or_else(|| panic!("button {} has no parent", seed.id));
        let parent = by_id
            .get(parent_id)
            .unwrap_or_else(|| panic!("button {} parent {parent_id} missing", seed.id));
        assert!(
            matches!(parent.menu_type.as_str(), "dir" | "menu"),
            "button {} hangs on {} ({})",
            seed.id,
            parent.id,
            parent.menu_type
        );
        assert!(
            !seed.visible,
            "button {} must stay hidden from navigation",
            seed.id
        );
        assert!(
            seed.path.is_none() && seed.component_key.is_none(),
            "button {} must not carry route fields",
            seed.id
        );
    }
}
