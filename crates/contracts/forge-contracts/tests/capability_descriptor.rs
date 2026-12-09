use forge_contracts::canonical::canonical_json_sha256;
use forge_contracts::capability::{
    AuditClass, CapabilityDescriptor, CapabilityErrorCode, CapabilityKind, CapabilityPolicy,
    EffectClass, IdempotencyClass, SchemaRef, CAPABILITY_DESCRIPTOR_FORMAT,
};
use serde_json::json;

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
        .description("Create an order")
        .kind(CapabilityKind::Command)
        .policy(base_policy())
        .effect(EffectClass::Mutating)
        .idempotency(IdempotencyClass::Supported)
        .audit(AuditClass::Required)
        .trace(true)
}

fn sample_object_schema() -> serde_json::Value {
    json!({
        "type": "object",
        "properties": {
            "sku": { "type": "string" }
        },
        "required": ["sku"],
        "additionalProperties": false
    })
}

#[test]
fn valid_descriptor_builds() {
    let desc = valid_builder().build().expect("valid");
    assert_eq!(desc.id, "orders.create");
    assert_eq!(desc.version.to_string(), "1.2.0");
    assert_eq!(desc.description, "Create an order");
    assert_eq!(desc.format_version, CAPABILITY_DESCRIPTOR_FORMAT);
    assert!(!desc.policy.policy.is_empty());
    assert!(!desc.policy.permissions.is_empty());
}

#[test]
fn empty_id_is_rejected() {
    let err = CapabilityDescriptor::builder("")
        .version("1.0.0")
        .description("x")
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
fn empty_description_is_rejected() {
    let err = valid_builder()
        .description("   ")
        .build()
        .expect_err("empty description");
    assert_eq!(err.code, CapabilityErrorCode::SchemaInvalid);
}

#[test]
fn invalid_version_is_rejected() {
    let err = CapabilityDescriptor::builder("orders.create")
        .version("not-a-version")
        .description("Create an order")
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
fn schema_inline_checksum_is_order_independent() {
    let a = json!({"b": 1, "a": 2});
    let b = json!({"a": 2, "b": 1});
    assert_eq!(canonical_json_sha256(&a), canonical_json_sha256(&b));

    let left = SchemaRef::inline("orders.create.input", "1.0.0", a.clone()).expect("left");
    let right = SchemaRef::inline("orders.create.input", "1.0.0", b.clone()).expect("right");
    assert_eq!(left.checksum, right.checksum);
    assert_eq!(left.document, a);
    assert_eq!(right.document, b);
}

#[test]
fn schema_inline_stores_exact_document() {
    let document = sample_object_schema();
    let schema =
        SchemaRef::inline("orders.create.input", "1.0.0", document.clone()).expect("inline");
    assert_eq!(schema.document, document);
    assert_eq!(schema.id, "orders.create.input");
    assert_eq!(schema.version.to_string(), "1.0.0");
    assert!(schema.checksum.starts_with("sha256:"));
}

#[test]
fn non_object_schema_is_still_parseable_at_contract_layer() {
    let document = json!({ "type": "string" });
    let schema =
        SchemaRef::inline("orders.create.input", "1.0.0", document.clone()).expect("inline");
    assert_eq!(schema.document, document);
    let desc = valid_builder()
        .input(schema)
        .build()
        .expect("contract layer accepts non-object; Agent projection rejects later");
    assert_eq!(
        desc.input.as_ref().map(|s| s.document.get("type")),
        Some(Some(&json!("string")))
    );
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
fn current_major_json_round_trips_with_description_and_document() {
    let desc = valid_builder()
        .input_schema("orders.create.input", "1.0.0", sample_object_schema())
        .build()
        .expect("valid");
    let bytes = desc.to_json().expect("ser");
    let restored = CapabilityDescriptor::from_json(&bytes).expect("de");
    assert_eq!(restored.format_version, CAPABILITY_DESCRIPTOR_FORMAT);
    assert_eq!(restored.id, desc.id);
    assert_eq!(restored.description, "Create an order");
    assert_eq!(restored.version, desc.version);
    assert_eq!(restored.kind, CapabilityKind::Command);
    assert_eq!(
        restored.input.as_ref().map(|s| s.document.clone()),
        Some(sample_object_schema())
    );
    assert!(restored
        .input
        .as_ref()
        .map(|s| s.checksum.starts_with("sha256:"))
        .unwrap_or(false));
}

#[test]
fn old_descriptor_without_description_is_rejected() {
    let value = json!({
        "format_version": CAPABILITY_DESCRIPTOR_FORMAT,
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
    let bytes = serde_json::to_vec(&value).unwrap();
    let err = CapabilityDescriptor::from_json(&bytes).expect_err("missing description");
    assert_eq!(err.code, CapabilityErrorCode::SchemaInvalid);
}

#[test]
fn old_schema_ref_without_document_is_rejected() {
    let value = json!({
        "format_version": CAPABILITY_DESCRIPTOR_FORMAT,
        "id": "orders.create",
        "version": "1.0.0",
        "description": "Create an order",
        "kind": "Command",
        "input": {
            "id": "orders.create.input",
            "version": "1.0.0",
            "checksum": "sha256:abc"
        },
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
    let bytes = serde_json::to_vec(&value).unwrap();
    let err = CapabilityDescriptor::from_json(&bytes).expect_err("missing document");
    assert_eq!(err.code, CapabilityErrorCode::SchemaInvalid);
}

#[test]
fn unknown_major_format_is_rejected() {
    let value = json!({
        "format_version": 999,
        "id": "orders.create",
        "version": "1.0.0",
        "description": "Create an order",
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
    let bytes = serde_json::to_vec(&value).unwrap();
    let err = CapabilityDescriptor::from_json(&bytes).expect_err("unknown major");
    assert_eq!(err.code, CapabilityErrorCode::SchemaVersionUnsupported);
    assert_eq!(err.code.as_code(), "CAPABILITY_SCHEMA_VERSION_UNSUPPORTED");
}
