//! Distribution provider contract (Plan 2 Task 4).

use std::collections::BTreeSet;
use std::sync::Arc;

use forge_compose::{build_capability_catalog, CapabilityObservation};
use forge_contracts::capability::CapabilityContribution;
use forge_kernel::core::{IdempotencyKey, ModuleId};
use forge_kernel::module::ModuleAppBuilder;
use forge_module_distribution::api::{
    DistributionService, DistributionSurface, DEFAULT_BASE_BPS,
};
use forge_module_distribution::{
    test_user_ctx, DistributionModule, DistributionModuleSurface, MemoryDistributionService,
};

#[test]
fn plan_for_returns_default_1000_bps() {
    let svc = MemoryDistributionService::new();
    svc.set_hooks(forge_module_distribution_api::DistributionHooks::new(Arc::new(
        forge_module_distribution::DefaultCommissionHook,
    )));
    let ctx = test_user_ctx();
    let plan = svc.plan_for(&ctx, "buyer-1", 10_000).expect("plan");
    assert_eq!(plan.commission_bps, DEFAULT_BASE_BPS);
    assert_eq!(plan.commission_bps, 1000);
    assert_eq!(plan.total_cents, 10_000);
}

#[test]
fn accrue_is_idempotent_by_key() {
    let svc = MemoryDistributionService::new();
    svc.set_hooks(forge_module_distribution_api::DistributionHooks::new(Arc::new(
        forge_module_distribution::DefaultCommissionHook,
    )));
    let ctx = test_user_ctx();
    let key = IdempotencyKey::new("order:o-1").expect("key");
    let a = svc.accrue(&ctx, &key, "o-1", 10_000).expect("first");
    let b = svc.accrue(&ctx, &key, "o-1", 10_000).expect("retry");
    assert_eq!(a, b);
    assert_eq!(svc.accrual_count(), 1);
    let events = svc.outbox_events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].order_id, "o-1");
    assert_eq!(events[0].bps, 1000);
}

#[test]
fn surface_capability_ids_each_have_a_binding() {
    let ids = DistributionModuleSurface::capability_ids();
    assert_eq!(ids, &["distribution.plan_for", "distribution.accrue"]);

    let module = DistributionModule::memory();
    let app = ModuleAppBuilder::new()
        .module(module)
        .build()
        .expect("build module app");
    let contrib = app
        .contributions()
        .get::<CapabilityContribution>()
        .expect("CapabilityContribution");

    let bound: BTreeSet<&str> = contrib
        .entries()
        .iter()
        .map(|e| e.binding.descriptor().id.as_str())
        .collect();
    for id in ids {
        assert!(
            bound.contains(id),
            "public surface id `{id}` lacks CapabilityBinding"
        );
    }

    let observations: Vec<CapabilityObservation> = contrib
        .entries()
        .iter()
        .map(|e| CapabilityObservation {
            module_id: e.module_id.clone(),
            binding: e.binding.clone(),
        })
        .collect();
    let catalog = build_capability_catalog(
        &[ModuleId::new(forge_module_distribution_api::MODULE_ID)],
        observations,
    )
    .expect("catalog");
    for id in ids {
        assert!(
            catalog.get(id).is_some(),
            "catalog missing capability `{id}`"
        );
    }
}

#[tokio::test]
async fn module_registers_distribution_service_in_di() {
    let module = DistributionModule::memory();
    let app = ModuleAppBuilder::new()
        .module(module)
        .build()
        .expect("build");
    let svc = app
        .container()
        .resolve::<dyn DistributionService>()
        .await
        .expect("DistributionService bound");
    let plan = svc
        .plan_for(&test_user_ctx(), "b1", 500)
        .expect("plan via DI");
    assert_eq!(plan.commission_bps, 1000);
}
