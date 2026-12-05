use forge_contracts::capability::{
    AuditClass, CapabilityDescriptor, CapabilityErrorCode, CapabilityKind, CapabilityPolicy,
    EffectClass, IdempotencyClass, SchemaRef, CAPABILITY_DESCRIPTOR_FORMAT,
};

fn base_policy() -> CapabilityPolicy {
    CapabilityPolicy {
        policy: "orders.write".into(),
        permissions: vec!["orders.create".into()],
        scopes: vec!["orders.scope.dept".into()],
        obligations: vec![],
    }
}

fn valid_builder() -> forge_contracts::capability::CapabilityDescriptorBuilder {
    CapabilityDescriptor::builder("orders.create")
        .version("1.2.0")
        .kind(CapabilityKind::Command)
        .policy(base_policy())
        .effect(EffectClass::Mutating)
        .idempotency(IdempotencyClass::Supported)
        .audit(AuditClass::Required)
        .trace(true)
}

#[test]
fn valid_descriptor_builds() {
    let desc = valid_builder().build().expect("valid");
    assert_eq!(desc.id, "orders.create");
    assert_eq!(desc.version.to_string(), "1.2.0");
    assert_eq!(desc.format_version, CAPABILITY_DESCRIPTOR_FORMAT);
    assert!(!desc.policy.policy.is_empty());
    assert!(!desc.policy.permissions.is_empty());
}

#[test]
fn empty_id_is_rejected() {
    let err = CapabilityDescriptor::builder("")
        .version("1.0.0")
        .kind(CapabilityKind::Query)
        .policy(base_policy())
        .effect(EffectClass::ReadOnly)
        .idempotency(IdempotencyClass::NotApplicable)
        .audit(AuditClass::NotApplicable)
        .trace(false)
        .build()
        .expect_err("empty id");
    assert_eq!(err.code.as_code(), "CAPABILITY_SCHEMA_INVALID");
    assert_eq!(err.code, CapabilityErrorCode::SchemaInvalid);
}

#[test]
fn invalid_version_is_rejected() {
    let err = CapabilityDescriptor::builder("orders.create")
        .version("not-a-version")
        .kind(CapabilityKind::Command)
        .policy(base_policy())
        .effect(EffectClass::Mutating)
        .idempotency(IdempotencyClass::Supported)
        .audit(AuditClass::Required)
        .trace(true)
        .build()
        .expect_err("bad version");
    assert_eq!(err.code, CapabilityErrorCode::VersionIncompatible);
    assert_eq!(err.code.as_code(), "CAPABILITY_VERSION_INCOMPATIBLE");
}

#[test]
fn duplicate_policy_demands_are_rejected() {
    let policy = CapabilityPolicy {
        policy: "orders.write".into(),
        permissions: vec!["orders.create".into(), "orders.create".into()],
        scopes: vec![],
        obligations: vec![],
    };
    let err = valid_builder()
        .policy(policy)
        .build()
        .expect_err("duplicate permission");
    assert_eq!(err.code, CapabilityErrorCode::SchemaInvalid);
    assert_eq!(err.code.as_code(), "CAPABILITY_SCHEMA_INVALID");
}

#[test]
fn schema_ref_without_checksum_is_rejected() {
    let schema = SchemaRef::parse("orders.create.input", "1.0.0", "").expect("parse version");
    let err = valid_builder()
        .input(schema)
        .build()
        .expect_err("empty checksum");
    assert_eq!(err.code, CapabilityErrorCode::SchemaInvalid);
    assert_eq!(err.code.as_code(), "CAPABILITY_SCHEMA_INVALID");
}

#[test]
fn destructive_without_required_idempotency_is_rejected() {
    let err = valid_builder()
        .effect(EffectClass::Destructive)
        .idempotency(IdempotencyClass::Supported)
        .audit(AuditClass::Required)
        .build()
        .expect_err("destructive needs Required idempotency");
    assert_eq!(err.code, CapabilityErrorCode::EffectContractInvalid);
    assert_eq!(err.code.as_code(), "CAPABILITY_EFFECT_CONTRACT_INVALID");
}

#[test]
fn mutating_without_audit_declaration_is_rejected() {
    let err = valid_builder()
        .effect(EffectClass::Mutating)
        .idempotency(IdempotencyClass::Supported)
        .audit(AuditClass::NotApplicable)
        .build()
        .expect_err("mutating needs audit");
    assert_eq!(err.code, CapabilityErrorCode::EffectContractInvalid);
    assert_eq!(err.code.as_code(), "CAPABILITY_EFFECT_CONTRACT_INVALID");
}

#[test]
fn current_major_json_round_trips() {
    let desc = valid_builder()
        .input(SchemaRef::parse("orders.create.input", "1.0.0", "sha256:abc").expect("schema"))
        .build()
        .expect("valid");
    let bytes = desc.to_json().expect("ser");
    let restored = CapabilityDescriptor::from_json(&bytes).expect("de");
    assert_eq!(restored.format_version, CAPABILITY_DESCRIPTOR_FORMAT);
    assert_eq!(restored.id, desc.id);
    assert_eq!(restored.version, desc.version);
    assert_eq!(restored.kind, CapabilityKind::Command);
    assert_eq!(
        restored.input.as_ref().map(|s| s.checksum.as_str()),
        Some("sha256:abc")
    );
}

#[test]
fn unknown_major_format_is_rejected() {
    let mut value = serde_json::json!({
        "format_version": 999,
        "id": "orders.create",
        "version": "1.0.0",
        "kind": "Command",
        "input": null,
        "output": null,
        "policy": {
            "policy": "orders.write",
            "permissions": ["orders.create"],
            "scopes": [],
            "obligations": []
        },
        "effect": "Mutating",
        "idempotency": "Supported",
        "audit": "Required",
        "trace": true
    });
    value["format_version"] = serde_json::json!(999);
    let bytes = serde_json::to_vec(&value).unwrap();
    let err = CapabilityDescriptor::from_json(&bytes).expect_err("unknown major");
    assert_eq!(err.code, CapabilityErrorCode::SchemaVersionUnsupported);
    assert_eq!(err.code.as_code(), "CAPABILITY_SCHEMA_VERSION_UNSUPPORTED");
}
