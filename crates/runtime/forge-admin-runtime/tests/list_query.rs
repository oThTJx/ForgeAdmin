use forge_admin_runtime::{parse_list_query, QueryParseError};
use std::collections::BTreeMap;

fn params(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

#[test]
fn parses_filter_array() {
    let params = params(&[
        ("filters[0][field]", "qty"),
        ("filters[0][operator]", "gte"),
        ("filters[0][value]", "3"),
        ("sorters[0][field]", "created_at"),
        ("sorters[0][order]", "desc"),
        ("pagination[page]", "2"),
        ("pagination[pageSize]", "25"),
    ]);
    let query = parse_list_query("orders", &params).expect("parse");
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
        parse_list_query("orders", &params),
        Err(QueryParseError::UnknownOperator(_))
    ));
}

#[test]
fn noncanonical_pagination_and_flat_filters_are_rejected() {
    for (key, value) in [
        ("_start", "0"),
        ("_end", "10"),
        ("_limit", "10"),
        ("offset", "0"),
        ("limit", "10"),
        ("start", "0"),
        ("_sort", "title"),
        ("_order", "asc"),
        ("sort", "title"),
        ("order", "asc"),
        ("status", "open"),
        ("title_contains", "acme"),
    ] {
        let params = params(&[(key, value)]);
        assert!(
            matches!(
                parse_list_query("orders", &params),
                Err(QueryParseError::UnsupportedParameter(_))
            ),
            "{key} must be rejected"
        );
    }
}

#[test]
fn canonical_page_size_is_bounded() {
    let params = params(&[
        ("pagination[page]", "3"),
        ("pagination[pageSize]", "999999"),
    ]);
    let query = parse_list_query("orders", &params).expect("parse");
    assert_eq!(query.offset(), 200);
    assert_eq!(query.limit(), 100);
}
