//! Affiliate pure hook extends distribution commission (Plan 2 Task 6).

use std::sync::Arc;

use forge_assembly::ContributedModule;
use forge_module_affiliate::{AffiliateModule, DuplicateCpsModule};
use forge_module_distribution::{test_user_ctx, DistributionModule};
use forge_module_distribution_api::DistributionService;

#[test]
fn affiliate_raises_commission_to_1200_bps() {
    let dist = DistributionModule::memory();
    let svc = dist.service();
    let mut contributions = dist.contribute().expect("distribution");
    contributions
        .merge(AffiliateModule::new().contribute().expect("affiliate"))
        .expect("compose");

    DistributionModule::install_contribution_hooks(&svc, &contributions.distribution_hooks)
        .expect("install hooks");

    let plan = svc
        .plan_for(&test_user_ctx(), "buyer-1", 10_000)
        .expect("plan");
    assert_eq!(plan.commission_bps, 1200);
}

#[test]
fn duplicate_cps_hook_code_fails_startup_install() {
    let dist = DistributionModule::memory();
    let svc = dist.service();
    let mut contributions = dist.contribute().expect("distribution");
    contributions
        .merge(AffiliateModule::new().contribute().expect("affiliate"))
        .expect("compose");
    contributions
        .merge(DuplicateCpsModule.contribute().expect("duplicate"))
        .expect("merge");

    let err = contributions.validate().expect_err("duplicate cps");
    let msg = err.to_string();
    assert!(
        msg.contains("cps"),
        "error must name duplicate code `cps`, got: {msg}"
    );
    let err = DistributionModule::install_contribution_hooks(
        &svc,
        &[
            Arc::new(forge_module_affiliate::CpsRule { bps: 1200 }),
            Arc::new(forge_module_affiliate::CpsRule { bps: 1300 }),
        ],
    )
    .expect_err("duplicate cps");
    assert!(err.to_string().contains("cps"));
}

#[test]
fn affiliate_compiles_against_api_only() {
    // Type-level proof: this crate's lib.rs imports distribution-api, not the provider.
    let _rule = forge_module_affiliate::CpsRule { bps: 1200 };
    let _arc: Arc<dyn forge_module_distribution_api::DistributionHook> = Arc::new(_rule);
}
