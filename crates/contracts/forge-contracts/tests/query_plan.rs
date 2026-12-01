use forge_contracts::data::{FilterExpr, FilterOperator, Pagination, Projection, QueryPlan, Value};

#[test]
fn query_plan_builder_retains_filters_and_projection() {
    let plan = QueryPlan::new("orders")
        .filter(FilterExpr::compare(
            "qty",
            FilterOperator::Gte,
            Value::I64(2),
        ))
        .filter(FilterExpr::is_in(
            "status",
            vec![Value::String("open".into()), Value::String("paid".into())],
        ))
        .project(Projection::Fields(vec!["id".into(), "qty".into()]))
        .paginate(Pagination::Offset {
            start: 0,
            limit: 20,
        });

    assert_eq!(plan.resource_id, "orders");
    assert_eq!(plan.filters.len(), 2);
    assert!(matches!(
        plan.projection,
        Projection::Fields(ref fields) if fields.len() == 2
    ));
    assert!(matches!(
        plan.pagination,
        Some(Pagination::Offset {
            start: 0,
            limit: 20
        })
    ));
}

#[test]
fn empty_or_filter_expr_is_constructible() {
    let expr = FilterExpr::Or(vec![]);
    assert!(matches!(expr, FilterExpr::Or(ref parts) if parts.is_empty()));
}
