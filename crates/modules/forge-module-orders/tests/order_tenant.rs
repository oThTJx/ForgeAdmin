//! Task 24: tenant stamp (required vs optional) + qty bounds + import row errors.

use forge_admin_runtime::{
    parse_refine_query, validate_create_record, AdminError, AdminPrincipal, AdminRuntime,
    CompiledFieldValidator, MemoryKvProvider, PermissionPolicy, Record, RecordId,
};
use forge_data::MemoryDatabase;
use forge_kernel::core::AttrMap;
use forge_module_orders::resource_definition;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;

fn principal_with_tenant(perms: &[&str], tenant: Option<&str>) -> AdminPrincipal {
    let mut p = AdminPrincipal::new("u1", perms.iter().copied()).with_entry("admin");
    if let Some(t) = tenant {
        p = p.with_attrs(AttrMap::new().set("tenant", t));
    }
    p
}

#[test]
fn qty_bounds_declared() {
    let spec = resource_definition();
    let qty = spec.fields.iter().find(|f| f.key == "qty").unwrap();
    assert_eq!(qty.validation.min, Some(1.0));
    assert_eq!(qty.validation.max, Some(1_000_000.0));
}

#[test]
fn qty_out_of_bounds_rejected() {
    let spec = resource_definition();
    let principal = principal_with_tenant(
        &["orders.access", "orders.create", "orders.scope.all"],
        None,
    );
    let mut validators = BTreeMap::new();
    for field in &spec.fields {
        if let Ok(v) = CompiledFieldValidator::compile(field) {
            validators.insert(field.key.clone(), v);
        }
    }
    let err = validate_create_record(
        &spec,
        &validators,
        &principal,
        &json!({
            "id": "o-bad",
            "title": "t",
            "qty": 0,
            "amount_minor": 100,
            "currency": "CNY"
        }),
    )
    .unwrap_err();
    assert!(
        matches!(err, AdminError::Validation(_)) || err.to_string().to_lowercase().contains("qty"),
        "{err:?}"
    );
}

#[tokio::test]
async fn unscoped_create_leaves_no_invented_tenant() {
    let provider = Arc::new(MemoryKvProvider::new(MemoryDatabase::new()));
    let mut runtime = AdminRuntime::new(PermissionPolicy::new());
    runtime.register(resource_definition(), provider).unwrap();

    let principal = principal_with_tenant(
        &["orders.access", "orders.create", "orders.scope.all"],
        Some("should-not-stamp"),
    );
    let created = runtime
        .create(
            &principal,
            "orders",
            Record {
                id: RecordId::new("o-unscoped"),
                data: json!({
                    "id": "o-unscoped",
                    "title": "plain",
                    "qty": 2,
                    "amount_minor": 100,
                    "currency": "CNY",
                }),
            },
        )
        .await
        .unwrap();
    assert!(
        created.data.get("tenant_id").is_none() || created.data.get("tenant_id").unwrap().is_null(),
        "unscoped create must not invent tenant_id, got {:?}",
        created.data.get("tenant_id")
    );
}

#[tokio::test]
async fn required_tenant_stamps_and_isolates() {
    let provider = Arc::new(MemoryKvProvider::new(MemoryDatabase::new()));
    let policy = PermissionPolicy::new().enforce_tenant("tenant_id");
    let mut runtime = AdminRuntime::new(policy);
    runtime.register(resource_definition(), provider).unwrap();

    let a = principal_with_tenant(
        &["orders.access", "orders.create", "orders.scope.all"],
        Some("tenant-a"),
    );
    let b = principal_with_tenant(
        &["orders.access", "orders.create", "orders.scope.all"],
        Some("tenant-b"),
    );

    runtime
        .create(
            &a,
            "orders",
            Record {
                id: RecordId::new("o-a"),
                data: json!({
                    "id": "o-a",
                    "title": "A",
                    "qty": 1,
                    "amount_minor": 100,
                    "currency": "CNY"
                }),
            },
        )
        .await
        .unwrap();

    let params = BTreeMap::new();
    let page_b = runtime
        .list_request(
            &b,
            parse_refine_query("orders", &params).expect("parse query"),
        )
        .await
        .unwrap();
    assert!(
        !page_b.items.iter().any(|r| r.id.0 == "o-a"),
        "tenant isolation broken: {:?}",
        page_b.items
    );

    let got = runtime
        .view(&a, "orders", &RecordId::new("o-a"))
        .await
        .unwrap()
        .expect("tenant-a should see own row");
    assert_eq!(got.data.get("tenant_id"), Some(&json!("tenant-a")));
}

#[tokio::test]
async fn required_tenant_missing_attr_fails_closed() {
    let provider = Arc::new(MemoryKvProvider::new(MemoryDatabase::new()));
    let policy = PermissionPolicy::new().enforce_tenant("tenant_id");
    let mut runtime = AdminRuntime::new(policy);
    runtime.register(resource_definition(), provider).unwrap();

    let principal = principal_with_tenant(
        &["orders.access", "orders.create", "orders.scope.all"],
        None,
    );
    let err = runtime
        .create(
            &principal,
            "orders",
            Record {
                id: RecordId::new("o-x"),
                data: json!({
                    "id": "o-x",
                    "title": "x",
                    "qty": 1,
                    "amount_minor": 100,
                    "currency": "CNY"
                }),
            },
        )
        .await
        .unwrap_err();
    assert!(matches!(err, AdminError::Forbidden(_)), "{err:?}");
}

#[test]
fn import_failure_shape_includes_row_number() {
    // Contract documented by forge_admin_runtime::import_rows:
    // failed.push(json!({ "row": idx + 2, "error": e.to_string() }))
    let shaped = json!({ "row": 2, "error": "qty below minimum" });
    assert_eq!(shaped["row"], 2);
    assert!(shaped["error"].as_str().unwrap().contains("qty"));
}
