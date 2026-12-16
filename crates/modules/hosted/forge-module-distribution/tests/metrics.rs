//! Distribution metric descriptors (Plan 2 Task 11).

use forge_module_distribution::DistributionModule;
use forge_module_distribution_api::METRIC_COMMISSION;

#[test]
fn distribution_exposes_commission_metric() {
    let ids: Vec<_> = DistributionModule::metric_descriptors()
        .into_iter()
        .map(|m| m.id)
        .collect();
    assert!(ids.contains(&METRIC_COMMISSION.to_string()));
}

#[test]
fn distribution_metric_contribution_is_non_empty() {
    assert!(!DistributionModule::metric_contribution()
        .descriptors()
        .is_empty());
}
