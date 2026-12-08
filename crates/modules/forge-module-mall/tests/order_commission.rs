//! Mall → distribution commission flow (Plan 2 Task 5).

use std::sync::Arc;

use forge_assembly::ContributedModule;
use forge_kernel::module::ModuleAppBuilder;
use forge_module_distribution::api::DistributionService;
use forge_module_distribution::{
    DefaultCommissionHook, DistributionModule, MemoryDistributionService,
};
use forge_module_distribution_api::DistributionHooks;
use forge_module_mall::{test_user_ctx, MallModule};

fn wired_pair() -> (Arc<MemoryDistributionService>, MallModule) {
    let dist_svc = Arc::new(MemoryDistributionService::new());
    dist_svc.set_hooks(DistributionHooks::new(Arc::new(DefaultCommissionHook)));
    let mall = MallModule::new(Arc::clone(&dist_svc) as Arc<dyn DistributionService>);
    (dist_svc, mall)
}

#[test]
fn order_of_10000_cents_accrues_1000_bps_once() {
    let (dist, mall) = wired_pair();
    let ctx = test_user_ctx();
    let bps = mall
        .orders()
        .plan_commission_bps(&ctx, "buyer-1", 10_000)
        .expect("plan");
    assert_eq!(bps, 1000);

    let order = mall
        .orders()
        .create_order(&ctx, "buyer-1", 10_000, Some("ord-1"))
        .expect("create");
    assert_eq!(order.total_cents, 10_000);
    assert!(order.accrual_id.is_some());
    assert_eq!(dist.accrual_count(), 1);
    assert_eq!(mall.orders().order_count(), 1);
}

#[test]
fn retried_order_does_not_double_accrue() {
    let (dist, mall) = wired_pair();
    let ctx = test_user_ctx();
    let first = mall
        .orders()
        .create_order(&ctx, "buyer-1", 10_000, Some("ord-retry"))
        .expect("first");
    let second = mall
        .orders()
        .create_order(&ctx, "buyer-1", 10_000, Some("ord-retry"))
        .expect("retry");
    assert_eq!(first.accrual_id, second.accrual_id);
    assert_eq!(dist.accrual_count(), 1);
    assert_eq!(mall.orders().order_count(), 1);
    assert_eq!(mall.orders().retry_queue().len(), 0);
}

#[tokio::test]
async fn mall_and_distribution_compose_in_module_app() {
    let dist_mod = DistributionModule::memory();
    let dist_svc = dist_mod.service();
    let mall = MallModule::new(Arc::clone(&dist_svc) as Arc<dyn DistributionService>);
    let _app = ModuleAppBuilder::new()
        .module(dist_mod)
        .module(mall)
        .build()
        .expect("compose");
    // Typed services stay on module instances; Contribution no longer binds DI.
    let contributed = ContributedModule::contribute(&MallModule::new(
        Arc::clone(&dist_svc) as Arc<dyn DistributionService>
    ))
    .expect("contribute mall");
    assert!(contributed
        .resources
        .resources
        .iter()
        .any(|r| r.id == forge_module_mall::RESOURCE_ID));
}
