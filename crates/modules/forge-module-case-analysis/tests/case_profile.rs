//! Task 29D: case-analysis stays an optional Proof tracer.
//!
//! Enable → RunKind + Proof menu (reuses `ops.runs`); no product Admin resource /
//! dedicated registry page. Disable is proven by host compile strip (feature off).

use forge_assembly::ContributedModule;
use forge_module_case_analysis::{CaseAnalysisModule, COMPONENT_KEY, MENU_ID, MODULE_ID, RUN_KIND};

#[test]
fn enabled_contributes_run_kind_and_proof_menu() {
    let contributions = CaseAnalysisModule.contribute().expect("compose");
    assert_eq!(contributions.run_kinds.kinds, vec![RUN_KIND.to_string()]);
    let seed = contributions
        .menus
        .seeds
        .iter()
        .find(|m| m.id == MENU_ID)
        .expect("Proof menu");
    assert_eq!(seed.component_key.as_deref(), Some(COMPONENT_KEY));
    assert_eq!(seed.path.as_deref(), Some("/ops/runs"));
    assert!(
        seed.title.contains("Proof") || seed.title_i18n.values().any(|v| v.contains("Proof")),
        "menu must be Proof-labeled, got title={:?} i18n={:?}",
        seed.title,
        seed.title_i18n
    );
    assert_eq!(seed.owner_id, MODULE_ID);
}

#[test]
fn proof_tracer_has_no_admin_resource_surface() {
    let contributions = CaseAnalysisModule.contribute().expect("compose");
    assert!(
        contributions.resources.resources.is_empty(),
        "case-analysis must not ship product AdminResource (Proof only)"
    );
    assert!(
        contributions.providers.providers.is_empty(),
        "case-analysis must not ship ResourceProvider"
    );
}

#[test]
fn run_kind_constant_matches_executor_contract() {
    assert_eq!(RUN_KIND, "case.analysis");
    assert_eq!(COMPONENT_KEY, "ops.runs");
    assert_eq!(MENU_ID, "ops.case_analysis");
}
