//! Admin capability projection adapter (Plan 4A Task 1).

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use forge_admin_runtime::{
    project_admin, AdminProjection, AdminResourceSpec, ProjectionError, ProjectionErrorCode,
};
use forge_compose::{build_capability_catalog, CapabilityObservation};
use forge_contracts::admin::{
    ActionKind, ActionSelection, ActionSpec, LocalizedText, ViewKind, ViewSpec,
};
use forge_contracts::capability::{
    AuditClass, CapabilityBinding, CapabilityDescriptor, CapabilityError, CapabilityInvokeContext,
    CapabilityInvoker, CapabilityKind, CapabilityPolicy, EffectClass, IdempotencyClass,
};
use forge_kernel::core::ModuleId;
use serde_json::Value;

struct NoopInvoker;

impl CapabilityInvoker for NoopInvoker {
    fn invoke<'a>(
        &'a self,
        _ctx: CapabilityInvokeContext,
        _input: Value,
    ) -> Pin<Box<dyn Future<Output = Result<Value, CapabilityError>> + Send + 'a>> {
        Box::pin(async { Ok(Value::Null) })
    }
}

fn binding(id: &str, kind: CapabilityKind, effect: EffectClass) -> CapabilityBinding {
    let desc = CapabilityDescriptor::builder(id)
        .version("1.0.0")
        .description(format!("Capability {id}"))
        .kind(kind)
        .policy(CapabilityPolicy {
            policy: format!("{id}.policy"),
            permissions: vec![format!("{id}.access")],
            scopes: vec![],
            obligations: vec![],
        })
        .effect(effect)
        .idempotency(if effect == EffectClass::Destructive {
            IdempotencyClass::Required
        } else {
            IdempotencyClass::Supported
        })
        .audit(if effect == EffectClass::ReadOnly {
            AuditClass::NotApplicable
        } else {
            AuditClass::Required
        })
        .trace(true)
        .build()
        .expect("descriptor");
    CapabilityBinding::new(desc, Arc::new(NoopInvoker))
}

fn catalog(caps: Vec<(&str, CapabilityBinding)>) -> forge_compose::CapabilityCatalog {
    let module = ModuleId::new("forge.module.demo");
    let obs: Vec<_> = caps
        .into_iter()
        .map(|(_, b)| CapabilityObservation {
            module_id: module.clone(),
            binding: b,
        })
        .collect();
    build_capability_catalog(&[module], obs).expect("catalog")
}

fn action(name: &str) -> ActionSpec {
    ActionSpec {
        name: name.into(),
        kind: ActionKind::Record,
        permission: Some(format!("{name}.access")),
        selection: ActionSelection::Single,
        input_schema: None,
        output_schema: None,
        confirm: false,
        require_audit: true,
        require_idempotency: false,
        transactional: true,
        visible: true,
        labels: None,
    }
}

#[test]
fn projected_command_is_visible_as_admin_resource() {
    let catalog = catalog(vec![(
        "demo.ship",
        binding("demo.ship", CapabilityKind::Command, EffectClass::Mutating),
    )]);
    let projections = vec![AdminProjection {
        capability_id: "demo.ship".into(),
        version: semver::Version::new(1, 0, 0),
        resource_id: "demo.shipments".into(),
        labels: LocalizedText::new("Shipments"),
        views: vec![ViewSpec::generated(ViewKind::List)],
        actions: vec![action("ship")],
    }];
    let out = project_admin(&catalog, &projections, &[]).expect("project");
    assert!(out.diagnostics.is_empty());
    let resource = out
        .resources
        .iter()
        .find(|r| r.id == "demo.shipments")
        .expect("projected resource");
    assert!(resource.actions.iter().any(|a| a.name == "ship"));
    assert!(resource.views.list.enabled);
}

#[test]
fn non_crud_capability_composes_without_admin_projection() {
    let catalog = catalog(vec![(
        "demo.accrue",
        binding(
            "demo.accrue",
            CapabilityKind::Command,
            EffectClass::Mutating,
        ),
    )]);
    // Zero Admin projections → empty projected resources; capability still in catalog.
    let out = project_admin(&catalog, &[], &[]).expect("project");
    assert!(out.resources.is_empty());
    assert!(catalog.get("demo.accrue").is_some());
}

#[test]
fn legacy_admin_resource_contribution_unchanged_on_collision() {
    let catalog = catalog(vec![(
        "orders.cancel",
        binding(
            "orders.cancel",
            CapabilityKind::Command,
            EffectClass::Mutating,
        ),
    )]);
    let legacy = AdminResourceSpec::new("orders", "orders.access").action(action("legacy_cancel"));
    let projections = vec![AdminProjection {
        capability_id: "orders.cancel".into(),
        version: semver::Version::new(1, 0, 0),
        resource_id: "orders".into(),
        labels: LocalizedText::new("Orders projected"),
        views: vec![ViewSpec::generated(ViewKind::Detail)],
        actions: vec![action("projected_cancel")],
    }];
    let out =
        project_admin(&catalog, &projections, std::slice::from_ref(&legacy)).expect("project");
    assert!(out.diagnostics.iter().any(|d| {
        matches!(d, ProjectionError::Conflict(_)) && d.code() == ProjectionErrorCode::Conflict
    }));
    let orders = out
        .resources
        .iter()
        .find(|r| r.id == "orders")
        .expect("legacy wins");
    assert!(orders.actions.iter().any(|a| a.name == "legacy_cancel"));
    assert!(!orders.actions.iter().any(|a| a.name == "projected_cancel"));
    assert_eq!(orders.permissions.access, "orders.access");
}

#[test]
fn missing_capability_fails_closed() {
    let catalog = catalog(vec![]);
    let projections = vec![AdminProjection {
        capability_id: "missing.op".into(),
        version: semver::Version::new(1, 0, 0),
        resource_id: "missing".into(),
        labels: LocalizedText::new("Missing"),
        views: vec![],
        actions: vec![],
    }];
    let err = project_admin(&catalog, &projections, &[]).expect_err("missing");
    assert_eq!(err.code(), ProjectionErrorCode::CapabilityMissing);
    assert_eq!(err.as_code(), "PROJECTION_CAPABILITY_MISSING");
}
