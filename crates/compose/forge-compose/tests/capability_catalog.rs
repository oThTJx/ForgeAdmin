use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use forge_compose::{
    build_capability_catalog, preflight_capabilities, CapabilityCatalogError,
    CapabilityObservation, CAPABILITY_CATALOG_INSPECT_FORMAT,
};
use forge_contracts::capability::{
    AuditClass, CapabilityBinding, CapabilityDescriptor, CapabilityErrorCode,
    CapabilityInvokeContext, CapabilityInvoker, CapabilityKind, CapabilityPolicy, EffectClass,
    IdempotencyClass,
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

fn desc(id: &str, version: &str) -> CapabilityDescriptor {
    CapabilityDescriptor::builder(id)
        .version(version)
        .description(format!("Capability {id}"))
        .kind(CapabilityKind::Command)
        .policy(policy())
        .effect(EffectClass::Mutating)
        .idempotency(IdempotencyClass::Supported)
        .audit(AuditClass::Required)
        .trace(false)
        .build()
        .expect("descriptor")
}

fn binding(id: &str, version: &str) -> CapabilityBinding {
    CapabilityBinding::new(desc(id, version), Arc::new(Echo))
}

fn obs(module: &'static str, id: &str, version: &str) -> CapabilityObservation {
    CapabilityObservation {
        module_id: ModuleId::new(module),
        binding: binding(id, version),
    }
}

fn code(err: CapabilityCatalogError) -> CapabilityErrorCode {
    match err {
        CapabilityCatalogError::Code(c, _) => c,
        other => panic!("expected Code, got {other:?}"),
    }
}

#[test]
fn catalog_sorts_deterministically() {
    let modules = [
        ModuleId::new("forge.module.orders"),
        ModuleId::new("forge.module.crm"),
    ];
    let catalog = build_capability_catalog(
        &modules,
        vec![
            obs("forge.module.crm", "crm.lead.create", "1.0.0"),
            obs("forge.module.orders", "orders.create", "1.0.0"),
            obs("forge.module.orders", "orders.list", "1.0.0"),
        ],
    )
    .expect("catalog");
    let ids: Vec<_> = catalog
        .iter()
        .map(|e| e.capability_id().to_string())
        .collect();
    assert_eq!(
        ids,
        vec![
            "crm.lead.create".to_string(),
            "orders.create".to_string(),
            "orders.list".to_string()
        ]
    );
}

#[test]
fn unknown_owner_is_rejected() {
    let modules = [ModuleId::new("forge.module.orders")];
    let err = build_capability_catalog(
        &modules,
        vec![obs("forge.module.ghost", "orders.create", "1.0.0")],
    )
    .expect_err("unknown owner");
    let c = code(err);
    assert_eq!(c, CapabilityErrorCode::Unknown);
    assert_eq!(c.as_code(), "CAPABILITY_UNKNOWN");
}

#[test]
fn duplicate_capability_id_is_rejected() {
    let modules = [ModuleId::new("forge.module.orders")];
    let err = build_capability_catalog(
        &modules,
        vec![
            obs("forge.module.orders", "orders.create", "1.0.0"),
            obs("forge.module.orders", "orders.create", "1.0.0"),
        ],
    )
    .expect_err("duplicate");
    let c = code(err);
    assert_eq!(c, CapabilityErrorCode::Duplicate);
    assert_eq!(c.as_code(), "CAPABILITY_DUPLICATE");
}

#[test]
fn owner_conflict_is_rejected() {
    let modules = [
        ModuleId::new("forge.module.orders"),
        ModuleId::new("forge.module.crm"),
    ];
    let err = build_capability_catalog(
        &modules,
        vec![
            obs("forge.module.orders", "shared.cap", "1.0.0"),
            obs("forge.module.crm", "shared.cap", "1.0.0"),
        ],
    )
    .expect_err("owner conflict");
    let c = code(err);
    assert_eq!(c, CapabilityErrorCode::OwnerConflict);
    assert_eq!(c.as_code(), "CAPABILITY_OWNER_CONFLICT");
}

#[test]
fn incompatible_versions_are_rejected() {
    let modules = [ModuleId::new("forge.module.orders")];
    let err = build_capability_catalog(
        &modules,
        vec![
            obs("forge.module.orders", "orders.create", "1.0.0"),
            obs("forge.module.orders", "orders.create", "2.0.0"),
        ],
    )
    .expect_err("version incompatible");
    let c = code(err);
    assert_eq!(c, CapabilityErrorCode::VersionIncompatible);
    assert_eq!(c.as_code(), "CAPABILITY_VERSION_INCOMPATIBLE");
}

#[test]
fn absent_required_capability_is_rejected() {
    let modules = [ModuleId::new("forge.module.orders")];
    let err = preflight_capabilities(
        &modules,
        vec![obs("forge.module.orders", "orders.create", "1.0.0")],
        &["orders.create", "orders.approve"],
    )
    .expect_err("missing required");
    let c = code(err);
    assert_eq!(c, CapabilityErrorCode::Unknown);
    assert_eq!(c.as_code(), "CAPABILITY_UNKNOWN");
}

#[test]
fn preflight_accepts_satisfied_requirements() {
    let modules = [ModuleId::new("forge.module.orders")];
    let catalog = preflight_capabilities(
        &modules,
        vec![obs("forge.module.orders", "orders.create", "1.0.0")],
        &["orders.create"],
    )
    .expect("ok");
    assert_eq!(catalog.len(), 1);
}

#[test]
fn inspect_json_consumes_same_catalog_objects() {
    let modules = [
        ModuleId::new("forge.module.orders"),
        ModuleId::new("forge.module.crm"),
    ];
    let catalog = build_capability_catalog(
        &modules,
        vec![
            obs("forge.module.crm", "crm.lead.create", "1.0.0"),
            obs("forge.module.orders", "orders.create", "1.0.0"),
        ],
    )
    .expect("catalog");
    let inspect = catalog.inspect();
    assert_eq!(inspect.format_version, CAPABILITY_CATALOG_INSPECT_FORMAT);
    assert_eq!(inspect.capabilities.len(), 2);
    assert_eq!(inspect.capabilities[0].descriptor.id, "crm.lead.create");
    assert_eq!(inspect.capabilities[1].module_id, "forge.module.orders");

    let bytes = catalog.to_inspect_json().expect("json");
    let again = catalog.to_inspect_json().expect("json again");
    assert_eq!(bytes, again, "inspect JSON must be deterministic");
    let value: serde_json::Value = serde_json::from_slice(&bytes).expect("parse");
    assert_eq!(value["format_version"], CAPABILITY_CATALOG_INSPECT_FORMAT);
    assert_eq!(value["capabilities"].as_array().unwrap().len(), 2);
}
