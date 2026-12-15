//! Task 26: CRM export/import quality, dept scope, tenant_id declared.

use forge_admin_runtime::{
    export_bytes, import_rows, AdminPrincipal, AdminRuntime, MemoryKvProvider, PermissionPolicy,
    Record, RecordId, ResourceDataProvider, UserQuery,
};
use forge_data::MemoryDatabase;
use forge_kernel::core::AttrMap;
use forge_module_crm::resource_definitions;
use serde_json::json;
use std::sync::Arc;

fn all_perms(resource: &str) -> Vec<String> {
    ["access", "create", "update", "delete"]
        .into_iter()
        .map(|s| format!("{resource}.{s}"))
        .collect()
}

fn crm_admin() -> AdminPrincipal {
    let mut perms = Vec::new();
    for r in [
        "customers",
        "contacts",
        "opportunities",
        "activities",
        "products",
    ] {
        perms.extend(all_perms(r));
    }
    // Row access is role attrs (`data_scope=all`); permissions only gate actions.
    AdminPrincipal::new("admin", perms)
        .with_entry("admin")
        .with_attrs(AttrMap::new().set("data_scope", "all"))
}

fn register_all(policy: PermissionPolicy) -> AdminRuntime<PermissionPolicy> {
    let mut runtime = AdminRuntime::new(policy);
    for spec in resource_definitions() {
        let provider: Arc<dyn ResourceDataProvider> =
            Arc::new(MemoryKvProvider::new(MemoryDatabase::new()));
        runtime.register(spec, provider).expect("register");
    }
    runtime
}

#[test]
fn crm_resources_declare_tenant_id() {
    for spec in resource_definitions() {
        assert!(
            spec.fields.iter().any(|f| f.key == "tenant_id"),
            "{} must declare tenant_id for FORGE_TENANT_MODE=single|multi",
            spec.id
        );
        assert!(
            !spec.fields.iter().any(|f| f.key == "merged_into"),
            "{} must not declare merge columns",
            spec.id
        );
    }
}

#[tokio::test]
async fn tenant_policy_isolates_customers() {
    let mut runtime = AdminRuntime::new(PermissionPolicy::new().enforce_tenant("tenant_id"));
    let customers = resource_definitions()
        .into_iter()
        .find(|r| r.id == "customers")
        .expect("customers");
    let provider: Arc<dyn ResourceDataProvider> =
        Arc::new(MemoryKvProvider::new(MemoryDatabase::new()));
    runtime.register(customers, provider).expect("register");

    let default_admin = AdminPrincipal::new("admin", all_perms("customers"))
        .with_entry("admin")
        .with_attrs(
            AttrMap::new()
                .set("data_scope", "all")
                .set("tenant", "default"),
        );
    let tenant_b = AdminPrincipal::new("tenant_b_admin", all_perms("customers"))
        .with_entry("admin")
        .with_attrs(
            AttrMap::new()
                .set("data_scope", "all")
                .set("tenant", "tenant-b"),
        );

    runtime
        .create(
            &default_admin,
            "customers",
            Record {
                id: RecordId::new("c1"),
                data: json!({
                    "id": "c1",
                    "name": "Acme",
                    "status": "active",
                }),
            },
        )
        .await
        .expect("create default");
    runtime
        .create(
            &tenant_b,
            "customers",
            Record {
                id: RecordId::new("c2"),
                data: json!({
                    "id": "c2",
                    "name": "Beta",
                    "status": "active",
                }),
            },
        )
        .await
        .expect("create tenant-b");

    let page = runtime
        .list(&default_admin, UserQuery::new("customers").with_page(1, 50))
        .await
        .expect("list");
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].id.0, "c1");
    assert_eq!(page.items[0].data.get("tenant_id"), Some(&json!("default")));

    let cross = runtime
        .view(&default_admin, "customers", &RecordId::new("c2"))
        .await
        .expect("view");
    assert!(cross.is_none(), "cross-tenant view must be invisible");
}

#[tokio::test]
async fn export_import_round_trip_all_crm_resources() {
    let src = register_all(PermissionPolicy::new());
    let principal = crm_admin();

    src.create(
        &principal,
        "customers",
        Record {
            id: RecordId::new("c1"),
            data: json!({
                "id": "c1",
                "name": "Acme",
                "status": "active",
                "industry": "mfg",
                "dept_id": "root",
            }),
        },
    )
    .await
    .unwrap();
    src.create(
        &principal,
        "contacts",
        Record {
            id: RecordId::new("ct1"),
            data: json!({
                "id": "ct1",
                "customer_id": "c1",
                "name": "Alice",
                "dept_id": "root",
            }),
        },
    )
    .await
    .unwrap();
    src.create(
        &principal,
        "opportunities",
        Record {
            id: RecordId::new("o1"),
            data: json!({
                "id": "o1",
                "customer_id": "c1",
                "title": "Deal",
                "stage": "qualify",
                "amount": 10,
                "dept_id": "root",
            }),
        },
    )
    .await
    .unwrap();
    src.create(
        &principal,
        "activities",
        Record {
            id: RecordId::new("a1"),
            data: json!({
                "id": "a1",
                "customer_id": "c1",
                "subject": "Call",
                "kind": "call",
            }),
        },
    )
    .await
    .unwrap();
    src.create(
        &principal,
        "products",
        Record {
            id: RecordId::new("p1"),
            data: json!({
                "id": "p1",
                "sku": "SKU-1",
                "name": "Widget",
                "price": 5,
                "unit": "ea",
                "dept_id": "root",
            }),
        },
    )
    .await
    .unwrap();

    let dst = register_all(PermissionPolicy::new());
    for resource in [
        "customers",
        "contacts",
        "opportunities",
        "activities",
        "products",
    ] {
        let bytes = export_bytes(&src, &principal, UserQuery::new(resource))
            .await
            .unwrap_or_else(|e| panic!("export {resource}: {e}"));
        let (created, failed) = import_rows(&dst, &principal, resource, &bytes)
            .await
            .unwrap_or_else(|e| panic!("import {resource}: {e}"));
        assert!(failed.is_empty(), "{resource} import failures: {failed:?}");
        assert_eq!(created, 1, "{resource} created count");
        let page = dst
            .list(&principal, UserQuery::new(resource))
            .await
            .unwrap();
        assert_eq!(page.total, 1, "{resource} list total");
    }
}

#[tokio::test]
async fn import_reports_failed_rows_with_row_numbers() {
    let rt = register_all(PermissionPolicy::new());
    let principal = crm_admin();

    let mut wb = rust_xlsxwriter::Workbook::new();
    let sheet = wb.add_worksheet();
    sheet.write_string(0, 0, "id").unwrap();
    sheet.write_string(0, 1, "customer_id").unwrap();
    sheet.write_string(0, 2, "title").unwrap();
    sheet.write_string(0, 3, "stage").unwrap();
    sheet.write_string(0, 4, "amount").unwrap();
    sheet.write_string(1, 0, "bad-1").unwrap();
    sheet.write_string(1, 1, "c1").unwrap();
    sheet.write_string(1, 2, "Bad").unwrap();
    sheet.write_string(1, 3, "lead").unwrap(); // invalid enum
    sheet.write_number(1, 4, 1.0).unwrap();
    let bytes = wb.save_to_buffer().unwrap();

    let (created, failed) = import_rows(&rt, &principal, "opportunities", &bytes)
        .await
        .expect("per-row failures");
    assert_eq!(created, 0);
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_eq!(failed[0]["row"], 2);
    let err = failed[0]["error"].as_str().unwrap_or_default();
    assert!(
        err.to_lowercase().contains("validation")
            || err.to_lowercase().contains("enum")
            || err.to_lowercase().contains("stage"),
        "{err}"
    );
}

#[tokio::test]
async fn dept_scope_limits_customer_reads() {
    let mut rt = AdminRuntime::new(PermissionPolicy::new().scope_by_dept("dept_id"));
    let provider: Arc<dyn ResourceDataProvider> =
        Arc::new(MemoryKvProvider::new(MemoryDatabase::new()));
    let customers = resource_definitions()
        .into_iter()
        .find(|r| r.id == "customers")
        .unwrap();
    rt.register(customers, provider).unwrap();

    let admin = AdminPrincipal::new("admin", ["customers.access", "customers.create"])
        .with_entry("admin")
        .with_attrs(AttrMap::new().set("data_scope", "all"));

    for (id, dept) in [("c-root", "root"), ("c-other", "other")] {
        rt.create(
            &admin,
            "customers",
            Record {
                id: RecordId::new(id),
                data: json!({
                    "id": id,
                    "name": id,
                    "status": "active",
                    "dept_id": dept,
                }),
            },
        )
        .await
        .unwrap();
    }

    let scoped = AdminPrincipal::new("alice", ["customers.access", "customers.create"])
        .with_entry("admin")
        .with_attrs(
            AttrMap::new()
                .set("data_scope", "dept_and_sub")
                .set("dept_scope", "root"),
        );

    let page = rt.list(&scoped, UserQuery::new("customers")).await.unwrap();
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].id.0, "c-root");

    let hidden = rt
        .view(&scoped, "customers", &RecordId::new("c-other"))
        .await
        .unwrap();
    assert!(hidden.is_none(), "out-of-dept row must be invisible");
}
