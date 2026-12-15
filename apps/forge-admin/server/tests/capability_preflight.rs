//! Prove capability preflight runs before migration / listener side effects.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use forge_admin_server::wiring::capability_preflight::{
    run_pre_side_effect_gate, SideEffectMarkers,
};
use forge_compose::CapabilityObservation;
use forge_contracts::capability::{
    AuditClass, CapabilityBinding, CapabilityDescriptor, CapabilityInvokeContext,
    CapabilityInvoker, CapabilityKind, CapabilityPolicy, EffectClass, IdempotencyClass,
};
use forge_kernel::core::ModuleId;

struct Echo;

impl CapabilityInvoker for Echo {
    fn invoke(
        &self,
        _ctx: CapabilityInvokeContext,
        input: serde_json::Value,
    ) -> Pin<
        Box<
            dyn Future<
                    Output = Result<
                        serde_json::Value,
                        forge_contracts::capability::CapabilityError,
                    >,
                > + Send
                + '_,
        >,
    > {
        Box::pin(async move { Ok(input) })
    }
}

fn policy() -> CapabilityPolicy {
    CapabilityPolicy {
        policy: "orders.write".into(),
        permissions: vec!["orders.create".into()],
        scopes: vec![],
        obligations: vec![],
    }
}

fn binding(id: &str, version: &str) -> CapabilityBinding {
    let desc = CapabilityDescriptor::builder(id)
        .version(version)
        .description(format!("Capability {id}"))
        .kind(CapabilityKind::Command)
        .policy(policy())
        .effect(EffectClass::Mutating)
        .idempotency(IdempotencyClass::Supported)
        .audit(AuditClass::Required)
        .trace(false)
        .build()
        .expect("descriptor");
    CapabilityBinding::new(desc, Arc::new(Echo))
}

fn obs(module: &'static str, id: &str, version: &str) -> CapabilityObservation {
    CapabilityObservation {
        module_id: ModuleId::new(module),
        binding: binding(id, version),
    }
}

#[test]
fn capability_conflict_blocks_migration_and_listener_markers() {
    let modules = [ModuleId::new("forge.module.orders")];
    let observations = vec![
        obs("forge.module.orders", "orders.create", "1.0.0"),
        obs("forge.module.orders", "orders.create", "1.0.0"),
    ];
    let mut markers = SideEffectMarkers::default();
    let err = run_pre_side_effect_gate(
        &modules,
        observations,
        &[],
        &mut markers,
        |m| m.migration = true,
        |m| m.listener = true,
    )
    .expect_err("duplicate capability must fail preflight");

    assert!(
        err.contains("CAPABILITY_DUPLICATE") || err.contains("capability preflight"),
        "unexpected error: {err}"
    );
    assert!(
        !markers.migration,
        "migration marker must stay unset after preflight failure"
    );
    assert!(
        !markers.listener,
        "listener marker must stay unset after preflight failure"
    );
}

#[test]
fn missing_required_capability_blocks_side_effects() {
    let modules = [ModuleId::new("forge.module.orders")];
    let observations = vec![obs("forge.module.orders", "orders.create", "1.0.0")];
    let mut markers = SideEffectMarkers::default();
    let err = run_pre_side_effect_gate(
        &modules,
        observations,
        &["fixture.approve"],
        &mut markers,
        |m| m.migration = true,
        |m| m.listener = true,
    )
    .expect_err("missing required capability");

    assert!(
        err.contains("CAPABILITY_UNKNOWN"),
        "unexpected error: {err}"
    );
    assert!(!markers.migration);
    assert!(!markers.listener);
}

#[test]
fn successful_preflight_allows_ordered_side_effects() {
    let modules = [ModuleId::new("forge.module.orders")];
    let observations = vec![obs("forge.module.orders", "orders.create", "1.0.0")];
    let mut markers = SideEffectMarkers::default();
    let catalog = run_pre_side_effect_gate(
        &modules,
        observations,
        &["orders.create"],
        &mut markers,
        |m| m.migration = true,
        |m| m.listener = true,
    )
    .expect("preflight ok");

    assert_eq!(catalog.len(), 1);
    assert!(markers.migration);
    assert!(markers.listener);
}
