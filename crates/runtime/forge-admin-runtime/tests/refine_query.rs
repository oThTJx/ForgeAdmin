use forge_admin_runtime::{parse_refine_query, QueryParseError};
use std::collections::BTreeMap;

fn params(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

#[test]
fn parses_refine_filter_array() {
    let params = params(&[
        ("filters[0][field]", "qty"),
        ("filters[0][operator]", "gte"),
        ("filters[0][value]", "3"),
        ("sorters[0][field]", "created_at"),
        ("sorters[0][order]", "desc"),
        ("pagination[page]", "2"),
        ("pagination[pageSize]", "25"),
    ]);
    let query = parse_refine_query("orders", &params).expect("parse");
    assert_eq!(query.filters.len(), 1);
    assert_eq!(query.sorts[0].field, "created_at");
    assert_eq!(query.offset(), 25);
    assert_eq!(query.limit(), 25);
}

#[test]
fn unknown_operator_is_an_error() {
    let params = params(&[
        ("filters[0][field]", "qty"),
        ("filters[0][operator]", "sql"),
        ("filters[0][value]", "anything"),
    ]);
    assert!(matches!(
        parse_refine_query("orders", &params),
        Err(QueryParseError::UnknownOperator(_))
    ));
}

#[test]
fn conflicting_pagination_modes_error() {
    let params = params(&[
        ("pagination[page]", "1"),
        ("pagination[pageSize]", "10"),
        ("_start", "0"),
        ("_end", "10"),
    ]);
    assert!(matches!(
        parse_refine_query("orders", &params),
        Err(QueryParseError::ConflictingPagination)
    ));
}

#[test]
fn legacy_start_end_and_flat_eq_filters() {
    let params = params(&[
        ("_start", "10"),
        ("_end", "30"),
        ("_sort", "title"),
        ("_order", "asc"),
        ("status", "open"),
        ("title_contains", "acme"),
    ]);
    let query = parse_refine_query("orders", &params).expect("parse");
    assert_eq!(query.offset(), 10);
    assert_eq!(query.limit(), 20);
    assert_eq!(query.sorts[0].field, "title");
    assert_eq!(query.filters.len(), 2);
}
