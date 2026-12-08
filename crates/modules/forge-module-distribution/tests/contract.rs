//! Distribution provider contract (Plan 2 Task 4).

use std::collections::BTreeSet;
use std::sync::Arc;

use forge_assembly::ContributedModule;
use forge_compose::{build_capability_catalog, CapabilityObservation};
use forge_kernel::core::{IdempotencyKey, ModuleId};
use forge_kernel::module::ModuleAppBuilder;
use forge_module_distribution::api::{DistributionService, DistributionSurface, DEFAULT_BASE_BPS};
use forge_module_distribution::{
    test_user_ctx, DistributionModule, DistributionModuleSurface, MemoryDistributionService,
};

#[test]
fn plan_for_returns_default_1000_bps() {
    let svc = MemoryDistributionService::new();
    svc.set_hooks(forge_module_distribution_api::DistributionHooks::new(
        Arc::new(forge_module_distribution::DefaultCommissionHook),
    ));
    let ctx = test_user_ctx();
    let plan = svc.plan_for(&ctx, "buyer-1", 10_000).expect("plan");
    assert_eq!(plan.commission_bps, DEFAULT_BASE_BPS);
    assert_eq!(plan.commission_bps, 1000);
    assert_eq!(plan.total_cents, 10_000);
}

#[test]
fn accrue_is_idempotent_by_key() {
    let svc = MemoryDistributionService::new();
    svc.set_hooks(forge_module_distribution_api::DistributionHooks::new(
        Arc::new(forge_module_distribution::DefaultCommissionHook),
    ));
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
    let contrib = module.contribute().expect("contributions");
    let contrib = contrib
        .capabilities
        .first()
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

#[test]
fn typed_build_wires_memory_distribution_service() {
    use forge_data::{Executor, SharedExecutor};
    use forge_module_distribution::api::SharedDistributionService;

    let mem = Arc::new(MemoryDistributionService::new());
    mem.set_hooks(forge_module_distribution_api::DistributionHooks::new(
        Arc::new(forge_module_distribution::DefaultCommissionHook),
    ));
    let shared = SharedDistributionService(Arc::clone(&mem) as Arc<dyn DistributionService>);
    let exec = SharedExecutor(Arc::new(forge_data::MemoryDatabase::new()) as Arc<dyn Executor>);
    let module = forge_module_distribution::build(exec, Some(mem.clone()), Some(shared))
        .expect("typed build");
    let _ = ModuleAppBuilder::new()
        .module_arc(module)
        .build()
        .expect("lifecycle build");
    let plan = mem
        .plan_for(&test_user_ctx(), "b1", 500)
        .expect("plan via typed service");
    assert_eq!(plan.commission_bps, 1000);
}
