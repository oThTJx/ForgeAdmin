//! Task 29D: case-analysis stays an optional Proof tracer.
//!
//! Enable → RunKind only (the host-owned Runs page is the UI entry); no product
//! Admin resource and no duplicate `/ops/runs` menu.

use forge_assembly::ContributedModule;
use forge_module_case_analysis::{CaseAnalysisModule, RUN_KIND};

#[test]
fn enabled_contributes_run_kind_without_duplicate_menu() {
    let contributions = CaseAnalysisModule.contribute().expect("compose");
    assert_eq!(contributions.run_kinds.kinds, vec![RUN_KIND.to_string()]);
    assert!(
        contributions.menus.seeds.is_empty(),
        "the host-owned Runs menu is the only /ops/runs entry"
    );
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
