//! Task 25: opportunity title/stage contract + customer relation filters.

use forge_admin_runtime::{
    parse_list_query, validate_create_record, AdminError, AdminPrincipal, AdminRuntime,
    CompiledFieldValidator, MemoryKvProvider, PermissionPolicy, Record, RecordId,
};
use forge_data::MemoryDatabase;
use forge_kernel::core::AttrMap;
use forge_module_crm::resource_definitions;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;

fn crm_principal(perms: &[&str]) -> AdminPrincipal {
    // Row access is role attrs (`data_scope=all`); permissions only gate actions.
    AdminPrincipal::new("u1", perms.iter().copied())
        .with_entry("admin")
        .with_attrs(AttrMap::new().set("data_scope", "all"))
}

fn opportunity_spec() -> forge_admin_runtime::AdminResourceSpec {
    resource_definitions()
        .into_iter()
        .find(|r| r.id == "opportunities")
        .expect("opportunities")
}

fn customer_spec() -> forge_admin_runtime::AdminResourceSpec {
    resource_definitions()
        .into_iter()
        .find(|r| r.id == "customers")
        .expect("customers")
}

fn compile_validators(
    spec: &forge_admin_runtime::AdminResourceSpec,
) -> BTreeMap<String, CompiledFieldValidator> {
    let mut validators = BTreeMap::new();
    for field in &spec.fields {
        validators.insert(
            field.key.clone(),
            CompiledFieldValidator::compile(field).unwrap_or_else(|e| {
                panic!("compile {}: {e}", field.key);
            }),
        );
    }
    validators
}

#[test]
fn opportunity_form_uses_title_not_name() {
    let spec = opportunity_spec();
    assert!(
        spec.fields.iter().any(|f| f.key == "title"),
        "title field required"
    );
    assert!(
        !spec.fields.iter().any(|f| f.key == "name"),
        "opportunities must not declare name"
    );
    assert!(
        spec.views.create.fields.iter().any(|f| f == "title"),
        "create view must include title"
    );
    assert!(
        !spec.views.create.fields.iter().any(|f| f == "name"),
        "create view must not include name"
    );
}

#[test]
fn stage_enum_matches_server_contract() {
    let spec = opportunity_spec();
    let stage = spec
        .fields
        .iter()
        .find(|f| f.key == "stage")
        .expect("stage");
    assert_eq!(
        stage.validation.enum_values,
        vec![
            "qualify".to_string(),
            "propose".to_string(),
            "negotiate".to_string(),
            "won".to_string(),
            "lost".to_string(),
        ]
    );
}

#[test]
fn stage_enum_mismatch_rejected() {
    let spec = opportunity_spec();
    let validators = compile_validators(&spec);
    let principal = crm_principal(&["opportunities.access", "opportunities.create"]);
    let err = validate_create_record(
        &spec,
        &validators,
        &principal,
        &json!({
            "id": "opp-bad",
            "customer_id": "c1",
            "title": "Bad stage",
            "stage": "lead",
            "amount": 1,
        }),
    )
    .unwrap_err();
    assert!(
        matches!(err, AdminError::Validation(_)),
        "expected validation error, got {err:?}"
    );
}

#[test]
fn customer_declares_has_many_relations() {
    let customers = customer_spec();
    let names: Vec<_> = customers
        .relations
        .iter()
        .map(|r| r.name.as_str())
        .collect();
    for expected in ["contacts", "opportunities", "activities"] {
        assert!(
            names.contains(&expected),
            "missing relation {expected}: {names:?}"
        );
    }
    for rel in &customers.relations {
        assert_eq!(rel.remote_key, "customer_id");
        assert!(rel.readable);
    }
}

#[tokio::test]
async fn relation_filter_isolates_by_customer_id() {
    let customers = Arc::new(MemoryKvProvider::new(MemoryDatabase::new()));
    let contacts = Arc::new(MemoryKvProvider::new(MemoryDatabase::new()));
    let mut runtime = AdminRuntime::new(PermissionPolicy::new());
    for spec in resource_definitions() {
        let provider = match spec.id.as_str() {
            "customers" => customers.clone() as Arc<dyn forge_admin_runtime::ResourceDataProvider>,
            "contacts" => contacts.clone() as _,
            _ => Arc::new(MemoryKvProvider::new(MemoryDatabase::new())) as _,
        };
        runtime.register(spec, provider).unwrap();
    }

    let principal = crm_principal(&[
        "customers.access",
        "customers.create",
        "contacts.access",
        "contacts.create",
    ]);

    runtime
        .create(
            &principal,
            "customers",
            Record {
                id: RecordId::new("c-a"),
                data: json!({ "id": "c-a", "name": "A", "status": "active" }),
            },
        )
        .await
        .unwrap();
    runtime
        .create(
            &principal,
            "contacts",
            Record {
                id: RecordId::new("ct-a"),
                data: json!({
                    "id": "ct-a",
                    "customer_id": "c-a",
                    "name": "Alice",
                }),
            },
        )
        .await
        .unwrap();
    runtime
        .create(
            &principal,
            "contacts",
            Record {
                id: RecordId::new("ct-b"),
                data: json!({
                    "id": "ct-b",
                    "customer_id": "c-other",
                    "name": "Bob",
                }),
            },
        )
        .await
        .unwrap();

    let mut params = BTreeMap::new();
    params.insert("filters[0][field]".into(), "customer_id".into());
    params.insert("filters[0][operator]".into(), "eq".into());
    params.insert("filters[0][value]".into(), "c-a".into());
    let page = runtime
        .list_request(
            &principal,
            parse_list_query("contacts", &params).expect("parse"),
        )
        .await
        .unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].id.0, "ct-a");
}

#[test]
fn opportunity_create_accepts_canonical_stage() {
    let spec = opportunity_spec();
    let validators = compile_validators(&spec);
    let principal = crm_principal(&["opportunities.access", "opportunities.create"]);
    let out = validate_create_record(
        &spec,
        &validators,
        &principal,
        &json!({
            "id": "opp-1",
            "customer_id": "c1",
            "title": "Annual deal",
            "stage": "propose",
            "amount": 100,
        }),
    )
    .expect("valid create");
    assert_eq!(out.get("title"), Some(&json!("Annual deal")));
    assert_eq!(out.get("stage"), Some(&json!("propose")));
    assert!(out.get("name").is_none());
}
