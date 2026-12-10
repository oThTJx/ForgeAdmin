//! Typed operators, field ACL, and scope attachment for secured query plans.

use forge_admin_runtime::{
    secure_query, secure_unsecured_query, AdminError, AdminPrincipal, AdminResourceSpec,
    ColumnType, PermissionPolicy, QueryParseError, TableResourceProvider, UnsecuredQueryRequest,
    UserQuery,
};
use forge_contracts::admin::FieldKind;
use forge_data::{
    FilterExpr, FilterOperator, Pagination, QueryPlan, SortDirection, SortSpec, Value,
};
use std::sync::Arc;

fn orders_resource() -> AdminResourceSpec {
    AdminResourceSpec::new("orders", "orders.access")
        .text_fields(["id", "qty", "status", "secret_score", "title"])
        .with_field_kind("qty", FieldKind::Int)
        .with_field_kind("status", FieldKind::Text)
        .with_field_kind("secret_score", FieldKind::Int)
        .with_field_kind("title", FieldKind::Text)
        .field_read_permission("secret_score", "orders.field.secret")
}

fn admin() -> AdminPrincipal {
    AdminPrincipal::new("u1", ["orders.access", "orders.field.secret"])
        .with_attrs(forge_kernel::core::AttrMap::new().set("data_scope", "all"))
}

fn restricted() -> AdminPrincipal {
    AdminPrincipal::new("u2", ["orders.access"])
        .with_attrs(forge_kernel::core::AttrMap::new().set("data_scope", "all"))
}

#[test]
fn gte_and_in_compile_on_declared_fields() {
    let request = UnsecuredQueryRequest {
        resource_id: "orders".into(),
        filters: vec![
            FilterExpr::compare("qty", FilterOperator::Gte, Value::String("2".into())),
            FilterExpr::is_in(
                "status",
                vec![Value::String("open".into()), Value::String("paid".into())],
            ),
        ],
        sorts: vec![],
        pagination: Some(Pagination::Offset {
            start: 0,
            limit: 10,
        }),
        search: None,
    };

    let secured = secure_unsecured_query(
        &PermissionPolicy::new(),
        &admin(),
        &orders_resource(),
        request,
    )
    .expect("secure");
    let plan = secured.plan();

    assert!(
        plan.filters.iter().any(|f| matches!(
            f,
            FilterExpr::Compare {
                field,
                op: FilterOperator::Gte,
                value: Value::I64(2)
            } if field == "qty"
        )),
        "qty gte must coerce to i64: {:?}",
        plan.filters
    );
    assert!(
        plan.filters.iter().any(|f| matches!(
            f,
            FilterExpr::CompareMany {
                field,
                op: FilterOperator::In,
                values
            } if field == "status"
                && values == &vec![Value::String("open".into()), Value::String("paid".into())]
        )),
        "status in must be preserved: {:?}",
        plan.filters
    );

    let db: Arc<dyn forge_data::Executor> = Arc::new(forge_data::MemoryDatabase::new());
    let provider = TableResourceProvider::new(
        db,
        "orders",
        "id",
        ["id", "qty", "status", "secret_score", "title"],
    )
    .with_column_types([("qty", ColumnType::Int), ("status", ColumnType::Text)]);
    let stmt = provider.list_statement(&secured);
    assert!(stmt.sql.contains("qty >="), "{}", stmt.sql);
    assert!(stmt.sql.contains("status IN"), "{}", stmt.sql);
    assert!(
        stmt.parameters.contains(&Value::I64(2)),
        "params: {:?}",
        stmt.parameters
    );
}

#[test]
fn hidden_field_filter_is_rejected() {
    let request = UnsecuredQueryRequest {
        resource_id: "orders".into(),
        filters: vec![FilterExpr::compare(
            "secret_score",
            FilterOperator::Eq,
            Value::String("9".into()),
        )],
        sorts: vec![],
        pagination: None,
        search: None,
    };

    let err = secure_unsecured_query(
        &PermissionPolicy::new(),
        &restricted(),
        &orders_resource(),
        request,
    )
    .expect_err("hidden filter");
    assert_eq!(err, AdminError::Forbidden("field_denied"));
}

#[test]
fn undeclared_operator_is_bad_request() {
    // Bypass parse_refine_query: inject an operator that FieldValueParser rejects for ints.
    let request = UnsecuredQueryRequest {
        resource_id: "orders".into(),
        filters: vec![FilterExpr::compare(
            "qty",
            FilterOperator::Contains,
            Value::String("2".into()),
        )],
        sorts: vec![],
        pagination: None,
        search: None,
    };

    let err = secure_unsecured_query(
        &PermissionPolicy::new(),
        &admin(),
        &orders_resource(),
        request,
    )
    .expect_err("bad op");
    match err {
        AdminError::BadRequest(msg) => {
            assert!(
                msg.contains("operator") || msg.contains("Contains"),
                "{msg}"
            );
        }
        other => panic!("expected BadRequest, got {other:?}"),
    }
}

#[test]
fn sort_on_hidden_field_is_rejected() {
    let request = UnsecuredQueryRequest {
        resource_id: "orders".into(),
        filters: vec![],
        sorts: vec![SortSpec {
            field: "secret_score".into(),
            direction: SortDirection::Asc,
        }],
        pagination: None,
        search: None,
    };

    let err = secure_unsecured_query(
        &PermissionPolicy::new(),
        &restricted(),
        &orders_resource(),
        request,
    )
    .expect_err("hidden sort");
    assert_eq!(err, AdminError::Forbidden("field_denied"));
}

#[test]
fn row_scope_is_attached_to_list_and_count_plans() {
    // `self` scope needs the owner column declared on the resource.
    let resource = orders_resource().text_fields(["owner_id"]);
    let principal = AdminPrincipal::new("alice", ["orders.access"]); // owner scope
    let request = UnsecuredQueryRequest {
        resource_id: "orders".into(),
        filters: vec![FilterExpr::compare(
            "status",
            FilterOperator::Eq,
            Value::String("open".into()),
        )],
        sorts: vec![],
        pagination: Some(Pagination::Offset { start: 0, limit: 5 }),
        search: None,
    };

    let secured = secure_unsecured_query(&PermissionPolicy::new(), &principal, &resource, request)
        .expect("secure");
    assert!(
        matches!(
            secured.scope(),
            forge_admin_runtime::RecordScope::AttrBound { key, value }
                if key == "owner_id" && value == "alice"
        ),
        "expected owner attr scope, got {:?}",
        secured.scope()
    );

    let db: Arc<dyn forge_data::Executor> = Arc::new(forge_data::MemoryDatabase::new());
    let provider = TableResourceProvider::new(
        db,
        "orders",
        "id",
        ["id", "qty", "status", "owner_id", "title"],
    );
    let list_sql = provider.list_statement(&secured).sql;
    let count_sql = provider.count_statement(&secured).sql;
    assert!(list_sql.contains("owner_id"), "list: {list_sql}");
    assert!(count_sql.contains("owner_id"), "count: {count_sql}");
    assert!(list_sql.contains("status"), "list: {list_sql}");
    assert!(count_sql.contains("status"), "count: {count_sql}");
}

#[test]
fn legacy_user_query_eq_and_contains_still_secure() {
    let mut q = UserQuery::new("orders");
    q.filters.insert("status".into(), "open".into());
    q.like_filters.insert("title".into(), "acme".into());
    let secured =
        secure_query(&PermissionPolicy::new(), &admin(), &orders_resource(), q).expect("secure");
    let plan: &QueryPlan = secured.plan();
    assert!(plan.filters.iter().any(|f| matches!(
        f,
        FilterExpr::Compare {
            field,
            op: FilterOperator::Eq,
            value: Value::String(v)
        } if field == "status" && v == "open"
    )));
    assert!(plan.filters.iter().any(|f| matches!(
        f,
        FilterExpr::Compare {
            field,
            op: FilterOperator::Contains,
            value: Value::String(v)
        } if field == "title" && v == "acme"
    )));
}

#[test]
fn parse_error_maps_for_unknown_operator() {
    let err = QueryParseError::UnknownOperator("bogus".into());
    assert!(err.to_string().contains("bogus"));
}
