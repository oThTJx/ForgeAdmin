//! SQL safety: fail-closed field allow-lists and identifier validation.

use forge_admin_runtime::{
    authorize_writable_fields, secure_query, AdminError, AdminPolicy, AdminPrincipal,
    PermissionPolicy, Record, RecordId, ResourceDefinition, TableResourceProvider, UserQuery,
};
use forge_data::{Executor, MemoryDatabase};
use serde_json::json;
use std::sync::Arc;

fn no_fields() -> ResourceDefinition {
    ResourceDefinition::new("x", "x.access")
}

fn principal() -> AdminPrincipal {
    AdminPrincipal::new("u", ["x.access"])
}

#[test]
fn empty_field_list_drops_filters_and_sort() {
    let mut q = UserQuery::new("x");
    q.filters.insert("evil".into(), "1".into());
    q.sort = Some("evil".into());

    let secured = secure_query(&PermissionPolicy::new(), &principal(), &no_fields(), q)
        .expect("secured query");

    assert!(
        secured.filters().is_empty(),
        "empty field list must not pass user filters through"
    );
    assert!(
        secured.sort().is_none(),
        "empty field list must not pass user sort through"
    );
}

#[test]
fn undeclared_and_unsafe_identifiers_are_dropped() {
    let resource = ResourceDefinition::new("x", "x.access").fields(["ok", "title;DROP"]);
    let mut q = UserQuery::new("x");
    q.filters.insert("ok".into(), "1".into());
    q.filters.insert("evil".into(), "1".into());
    q.filters.insert("title;DROP".into(), "1".into());
    q.sort = Some("ok".into());

    let secured =
        secure_query(&PermissionPolicy::new(), &principal(), &resource, q).expect("secured query");

    assert_eq!(secured.filters().len(), 1);
    assert!(secured.filters().contains_key("ok"));
    assert_eq!(secured.sort().map(|(f, _)| f), Some("ok"));

    let mut q2 = UserQuery::new("x");
    q2.sort = Some("title;DROP".into());
    let secured2 =
        secure_query(&PermissionPolicy::new(), &principal(), &resource, q2).expect("secured query");
    assert!(secured2.sort().is_none());
}

#[test]
fn projection_hides_everything_when_field_list_is_empty() {
    let record = Record {
        id: RecordId::new("r1"),
        data: json!({"a": 1, "b": 2}),
    };
    let projected = PermissionPolicy::new().project_record(&principal(), &no_fields(), record);
    assert_eq!(projected.data, json!({}));
}

#[test]
fn write_rejects_fields_when_allow_list_is_empty() {
    let err = authorize_writable_fields(
        &PermissionPolicy::new(),
        &principal(),
        &no_fields(),
        &json!({"a": 1}),
    )
    .expect_err("no field schema => no writes");
    assert_eq!(err, AdminError::Forbidden("field_not_declared"));
}

#[test]
fn write_rejects_unsafe_identifier_even_if_declared() {
    let resource = ResourceDefinition::new("x", "x.access").fields(["a;DROP"]);
    let err = authorize_writable_fields(
        &PermissionPolicy::new(),
        &principal(),
        &resource,
        &json!({"a;DROP": 1}),
    )
    .expect_err("metacharacters must be rejected");
    assert_eq!(err, AdminError::Forbidden("invalid_identifier"));
}

#[test]
fn injected_filter_never_reaches_sql() {
    let resource = ResourceDefinition::new("x", "x.access").fields(["a"]);
    let mut q = UserQuery::new("x");
    q.filters.insert("a; DROP TABLE x".into(), "1".into());
    q.sort = Some("a; DROP TABLE x".into());
    let secured =
        secure_query(&PermissionPolicy::new(), &principal(), &resource, q).expect("secured");
    let db: Arc<dyn Executor> = Arc::new(MemoryDatabase::new());
    let provider = TableResourceProvider::new(db, "x", "id", ["id", "a"]);
    let stmt = provider.list_statement(&secured);
    assert!(!stmt.sql.contains("DROP"), "sql was: {}", stmt.sql);
    assert!(!stmt.sql.contains(";"), "sql was: {}", stmt.sql);
}
