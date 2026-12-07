use forge_admin_runtime::{
    belongs_to_labeled, AdminActionSpec, AdminFieldSpec, AdminMeta, AdminPrincipal,
    AdminResourceSpec, AdminRuntime, MemoryJsonStore, PermissionPolicy,
};
use forge_contracts::admin::FilterSpec;
use std::sync::Arc;

fn customers_spec() -> forge_admin_runtime::AdminResourceSpec {
    AdminResourceSpec::new("customers", "customers.access")
        .named_action("create", "customers.create")
        .text_fields(["id", "owner_id", "name"])
}

fn orders_spec() -> forge_admin_runtime::AdminResourceSpec {
    AdminResourceSpec::new("orders", "orders.access")
        .named_action("create", "orders.create")
        .named_action("update", "orders.update")
        .text_fields(["id", "owner_id", "customer_id", "title", "internal_score"])
        .field_read_permission("internal_score", "orders.field.internal_score")
        .field(
            AdminFieldSpec::text("secret_note")
                .hidden()
                .read_permission("orders.field.secret_note"),
        )
        .filter(FilterSpec::on_field("by_title", "title"))
        .filter(FilterSpec::on_field("by_secret", "secret_note"))
        .relation(belongs_to_labeled("customer_id", "customers", "id", "name"))
        .action(
            AdminActionSpec::record("publish")
                .permission("orders.publish")
                .visible(true),
        )
        .action(
            AdminActionSpec::record("secret_op")
                .permission("orders.secret")
                .visible(true),
        )
        .action(
            AdminActionSpec::page("reindex")
                .permission("orders.reindex")
                .visible(false),
        )
}

fn order_editor() -> AdminPrincipal {
    AdminPrincipal::new(
        "alice",
        [
            "orders.access",
            "orders.create",
            "orders.update",
            "orders.publish",
            "orders.field.internal_score",
        ],
    )
}

fn order_viewer() -> AdminPrincipal {
    AdminPrincipal::new("bob", ["orders.access"])
}

fn customer_only() -> AdminPrincipal {
    AdminPrincipal::new("carol", ["customers.access", "customers.create"])
}

#[test]
fn resources_without_access_do_not_appear() {
    let doc = AdminMeta::build(
        &PermissionPolicy::new(),
        &customer_only(),
        &[customers_spec(), orders_spec()],
    );
    let ids: Vec<_> = doc.resources.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, vec!["customers"]);
    assert!(!doc.checksum.is_empty());
    assert_eq!(doc.schema_version, forge_admin_runtime::ADMIN_SPEC_VERSION);
}

#[test]
fn hidden_fields_excluded_from_views_filters_and_imports() {
    let doc = AdminMeta::build(
        &PermissionPolicy::new(),
        &order_editor(),
        &[customers_spec(), orders_spec()],
    );
    let orders = doc
        .resources
        .iter()
        .find(|r| r.id == "orders")
        .expect("orders");

    assert!(
        !orders.fields.iter().any(|f| f.key == "secret_note"),
        "fully hidden fields must not appear in field list"
    );
    assert!(!orders.views.list.iter().any(|k| k == "secret_note"));
    assert!(!orders.views.detail.iter().any(|k| k == "secret_note"));
    assert!(!orders.views.create.iter().any(|k| k == "secret_note"));
    assert!(!orders.filters.iter().any(|f| f.field == "secret_note"));
    assert!(!orders.import_fields.iter().any(|k| k == "secret_note"));
    assert!(!orders.export_fields.iter().any(|k| k == "secret_note"));
    assert!(orders.filters.iter().any(|f| f.field == "title"));
    assert!(orders.fields.iter().any(|f| f.key == "internal_score"));
}

#[test]
fn actions_include_visible_and_accessible_state() {
    let doc = AdminMeta::build(&PermissionPolicy::new(), &order_editor(), &[orders_spec()]);
    let orders = &doc.resources[0];
    let publish = orders
        .actions
        .iter()
        .find(|a| a.name == "publish")
        .expect("publish");
    assert!(publish.visible);
    assert!(publish.accessible);

    let secret = orders
        .actions
        .iter()
        .find(|a| a.name == "secret_op")
        .expect("secret_op");
    assert!(secret.visible);
    assert!(!secret.accessible);

    let reindex = orders
        .actions
        .iter()
        .find(|a| a.name == "reindex")
        .expect("reindex");
    assert!(!reindex.visible);
    assert!(!reindex.accessible);
}

#[test]
fn relation_target_omitted_when_inaccessible() {
    let with_customers = AdminMeta::build(
        &PermissionPolicy::new(),
        &AdminPrincipal::new(
            "alice",
            ["orders.access", "orders.create", "customers.access"],
        ),
        &[customers_spec(), orders_spec()],
    );
    let orders = with_customers
        .resources
        .iter()
        .find(|r| r.id == "orders")
        .expect("orders");
    assert!(orders
        .relations
        .iter()
        .any(|r| r.target_resource == "customers"));

    let without_customers = AdminMeta::build(
        &PermissionPolicy::new(),
        &order_viewer(),
        &[customers_spec(), orders_spec()],
    );
    let orders = without_customers
        .resources
        .iter()
        .find(|r| r.id == "orders")
        .expect("orders");
    assert!(
        !orders
            .relations
            .iter()
            .any(|r| r.target_resource == "customers"),
        "relation target must be omitted without target access"
    );
}

#[test]
fn document_includes_schema_version_and_checksum() {
    let a = AdminMeta::build(&PermissionPolicy::new(), &order_editor(), &[orders_spec()]);
    let b = AdminMeta::build(&PermissionPolicy::new(), &order_editor(), &[orders_spec()]);
    assert_eq!(a.schema_version, forge_admin_runtime::ADMIN_SPEC_VERSION);
    assert!(!a.checksum.is_empty());
    assert_eq!(a.checksum, b.checksum);
    assert!(!a.artifact_checksum.is_empty());
    assert_eq!(a.artifact_checksum, b.artifact_checksum);

    let viewer = AdminMeta::build(&PermissionPolicy::new(), &order_viewer(), &[orders_spec()]);
    // Different principal projection (field ACL) changes checksum.
    assert_ne!(a.checksum, viewer.checksum);
    // Artifact checksum is ACL-independent and matches export algorithm input.
    assert_eq!(a.artifact_checksum, viewer.artifact_checksum);
}

#[tokio::test]
async fn runtime_meta_resource_not_found_when_denied() {
    let mut runtime = AdminRuntime::new(PermissionPolicy::new());
    runtime
        .register(orders_spec(), Arc::new(MemoryJsonStore::new()))
        .expect("register");
    runtime
        .register(customers_spec(), Arc::new(MemoryJsonStore::new()))
        .expect("register");

    let doc = runtime.meta_document(&customer_only());
    assert_eq!(doc.resources.len(), 1);
    assert!(runtime.meta_resource(&customer_only(), "orders").is_err());
    assert!(runtime.meta_resource(&customer_only(), "customers").is_ok());
}
