use forge_data::{compile_query_plan, FilterExpr, FilterOperator, QueryPlan, Value};

#[test]
fn range_and_set_filters_compile_to_parameters() {
    let plan = QueryPlan::new("orders")
        .filter(FilterExpr::compare(
            "qty",
            FilterOperator::Gte,
            Value::I64(2),
        ))
        .filter(FilterExpr::is_in(
            "status",
            vec![Value::String("open".into()), Value::String("paid".into())],
        ));
    let query = compile_query_plan("orders", &plan).expect("compile");
    let compiled = query.compile();
    assert!(compiled.sql.contains("qty >= $1"), "sql={}", compiled.sql);
    assert!(
        compiled.sql.contains("status IN ($2, $3)"),
        "sql={}",
        compiled.sql
    );
}

#[test]
fn empty_or_is_always_false() {
    let plan = QueryPlan::new("orders").filter(FilterExpr::Or(vec![]));
    let sql = compile_query_plan("orders", &plan).unwrap().compile().sql;
    assert!(sql.contains("1 = 0"), "sql={sql}");
}

#[test]
fn string_and_null_filters_compile() {
    let plan = QueryPlan::new("orders")
        .filter(FilterExpr::starts_with("code", "AB"))
        .filter(FilterExpr::is_null("deleted_at"))
        .filter(FilterExpr::between("qty", Value::I64(1), Value::I64(10)));
    let sql = compile_query_plan("orders", &plan).unwrap().compile().sql;
    assert!(sql.contains("code LIKE $1"), "sql={sql}");
    assert!(sql.contains("deleted_at IS NULL"), "sql={sql}");
    assert!(sql.contains("qty BETWEEN $2 AND $3"), "sql={sql}");
}
