//! Mall metric descriptors (Plan 2 Task 11).

use forge_module_mall::{MallModule, METRIC_GMV, METRIC_ORDERS_COUNT};

#[test]
fn mall_exposes_orders_count_and_gmv_metrics() {
    let ids: Vec<_> = MallModule::metric_descriptors()
        .into_iter()
        .map(|m| m.id)
        .collect();
    assert!(ids.contains(&METRIC_ORDERS_COUNT.to_string()));
    assert!(ids.contains(&METRIC_GMV.to_string()));
}

#[test]
fn mall_metric_contribution_is_non_empty() {
    let contrib = MallModule::metric_contribution();
    assert!(!contrib.descriptors().is_empty());
}
