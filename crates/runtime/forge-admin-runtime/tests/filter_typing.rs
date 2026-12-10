//! Typed filter binding and NULL writes for the SQL Admin provider.

use forge_admin_runtime::{
    secure_query, AdminPrincipal, AdminResourceSpec, ColumnType, PermissionPolicy, Record,
    RecordId, TableResourceProvider, UserQuery,
};
use forge_contracts::admin::FieldKind;
use forge_data::{Executor, MemoryDatabase, Value};
use serde_json::json;
use std::sync::Arc;

fn provider() -> TableResourceProvider {
    let db: Arc<dyn Executor> = Arc::new(MemoryDatabase::new());
    TableResourceProvider::new(db, "notes", "id", ["id", "title", "published", "qty"])
        .with_column_types([
            ("title", ColumnType::Text),
            ("published", ColumnType::Bool),
            ("qty", ColumnType::Int),
        ])
}

fn resource() -> AdminResourceSpec {
    AdminResourceSpec::new("notes", "notes.access")
        .text_fields(["id", "title", "published", "qty"])
        .with_field_kind("published", FieldKind::Bool)
        .with_field_kind("qty", FieldKind::Int)
        .with_field_kind("title", FieldKind::Text)
}

fn principal() -> AdminPrincipal {
    AdminPrincipal::new("u", ["notes.access"])
        .with_attrs(forge_kernel::core::AttrMap::new().set("data_scope", "all"))
}

#[test]
fn bool_and_int_filters_bind_typed_values() {
    let mut q = UserQuery::new("notes");
    q.filters.insert("published".into(), "true".into());
    q.filters.insert("qty".into(), "2".into());
    let secured =
        secure_query(&PermissionPolicy::new(), &principal(), &resource(), q).expect("secured");
    let stmt = provider().list_statement(&secured);

    assert!(
        stmt.parameters.contains(&Value::Bool(true)),
        "published must bind as BOOLEAN: {:?}",
        stmt.parameters
    );
    assert!(
        stmt.parameters.contains(&Value::I64(2)),
        "qty must bind as BIGINT: {:?}",
        stmt.parameters
    );
}

#[test]
fn text_column_that_looks_numeric_stays_text() {
    let mut q = UserQuery::new("notes");
    q.filters.insert("title".into(), "123".into());
    let secured =
        secure_query(&PermissionPolicy::new(), &principal(), &resource(), q).expect("secured");
    let stmt = provider().list_statement(&secured);
    assert!(
        stmt.parameters.contains(&Value::String("123".into())),
        "declared TEXT column must not coerce to number: {:?}",
        stmt.parameters
    );
}

#[test]
fn null_values_emit_sql_null_literals_not_text_parameters() {
    let record = Record {
        id: RecordId::new("r1"),
        data: json!({"id": "r1", "title": "x", "published": null, "qty": null}),
    };
    let update = provider().update_statement(&record).expect("update stmt");
    assert!(update.sql.contains("published = NULL"), "{}", update.sql);
    assert!(update.sql.contains("qty = NULL"), "{}", update.sql);
    assert!(
        !update.parameters.iter().any(|v| matches!(v, Value::Null)),
        "NULL must be a literal, not a TEXT-bound parameter: {:?}",
        update.parameters
    );
    assert_eq!(update.parameters.len(), 2, "title + id only");

    let insert = provider().insert_statement(&record).expect("insert stmt");
    assert!(insert.sql.contains("NULL"), "{}", insert.sql);
    assert!(
        !insert.parameters.iter().any(|v| matches!(v, Value::Null)),
        "NULL must be a literal, not a TEXT-bound parameter: {:?}",
        insert.parameters
    );
    assert_eq!(insert.parameters.len(), 2, "id + title only");
}
