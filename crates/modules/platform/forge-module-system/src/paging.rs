//! Server-side paging / sort / search for admin list endpoints.
//!
//! Accepts canonical `pagination[page]` / `pagination[pageSize]`, canonical
//! `sorters[0][field|order]`, and `q` for substring search across record scalars.
//! This slices server output; stores that can page in SQL should do so later.

use forge_admin_runtime::{parse_page_request, QueryParseError};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

const MAX_LIMIT: u64 = 200;

#[derive(Debug, Clone)]
pub struct Page {
    pub start: u64,
    pub limit: u64,
    pub sort: Option<String>,
    pub desc: bool,
    pub q: Option<String>,
}

pub fn parse(
    params: &BTreeMap<String, String>,
    default_limit: u64,
) -> Result<Page, QueryParseError> {
    let page = parse_page_request(params, default_limit, MAX_LIMIT)?;
    let sort = params
        .get("sorters[0][field]")
        .cloned()
        .filter(|value| !value.trim().is_empty());
    let desc = params
        .get("sorters[0][order]")
        .is_some_and(|value| value.eq_ignore_ascii_case("desc"));
    let q = params
        .get("q")
        .cloned()
        .filter(|value| !value.trim().is_empty());
    Ok(Page {
        start: page.offset(),
        limit: page.page_size,
        sort,
        desc,
        q,
    })
}

/// Convert serializable records to JSON values before paging.
pub fn serialize_all<T: Serialize>(items: Vec<T>) -> Vec<Value> {
    items
        .into_iter()
        .map(|i| serde_json::to_value(i).unwrap_or(Value::Null))
        .collect()
}

/// Apply search + sort + slice. Returns `(page_items, total_after_search)`.
pub fn page_values(mut rows: Vec<Value>, page: &Page) -> (Vec<Value>, u64) {
    if let Some(q) = &page.q {
        let needle = q.to_lowercase();
        rows.retain(|row| json_contains(row, &needle));
    }
    if let Some(field) = &page.sort {
        rows.sort_by(|a, b| {
            let ord = cmp_json(a.get(field), b.get(field));
            if page.desc {
                ord.reverse()
            } else {
                ord
            }
        });
    }
    let total = rows.len() as u64;
    let start = page.start as usize;
    let mut items = if start >= rows.len() {
        Vec::new()
    } else {
        rows.split_off(start)
    };
    if items.len() > page.limit as usize {
        items.truncate(page.limit as usize);
    }
    (items, total)
}

fn json_contains(value: &Value, needle: &str) -> bool {
    match value {
        Value::Object(map) => map.values().any(|v| scalar_contains(v, needle)),
        other => scalar_contains(other, needle),
    }
}

fn scalar_contains(value: &Value, needle: &str) -> bool {
    match value {
        Value::String(s) => s.to_lowercase().contains(needle),
        Value::Number(n) => n.to_string().contains(needle),
        Value::Bool(b) => b.to_string().contains(needle),
        Value::Array(arr) => arr.iter().any(|v| scalar_contains(v, needle)),
        _ => false,
    }
}

fn cmp_json(a: Option<&Value>, b: Option<&Value>) -> std::cmp::Ordering {
    match (a, b) {
        (Some(Value::Number(x)), Some(Value::Number(y))) => x
            .as_f64()
            .partial_cmp(&y.as_f64())
            .unwrap_or(std::cmp::Ordering::Equal),
        _ => scalar_string(a).cmp(&scalar_string(b)),
    }
}

fn scalar_string(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(other) => other.to_string(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn params(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn parses_canonical_page_and_sorters() {
        let p = parse(
            &params(&[
                ("pagination[page]", "2"),
                ("pagination[pageSize]", "25"),
                ("sorters[0][field]", "name"),
                ("sorters[0][order]", "desc"),
            ]),
            20,
        )
        .expect("page");
        assert_eq!(p.start, 25);
        assert_eq!(p.limit, 25);
        assert_eq!(p.sort.as_deref(), Some("name"));
        assert!(p.desc);
    }

    #[test]
    fn rejects_noncanonical_aliases() {
        for key in [
            "_start", "_end", "_limit", "_sort", "_order", "offset", "limit",
        ] {
            assert!(parse(&params(&[(key, "1")]), 20).is_err(), "{key}");
        }
    }

    #[test]
    fn search_sort_slice() {
        let rows = vec![
            json!({"id": "1", "name": "Gamma"}),
            json!({"id": "2", "name": "Alpha"}),
            json!({"id": "3", "name": "Beta"}),
        ];
        let p = parse(
            &params(&[
                ("q", "a"),
                ("sorters[0][field]", "name"),
                ("pagination[page]", "1"),
                ("pagination[pageSize]", "2"),
            ]),
            20,
        )
        .expect("page");
        let (items, total) = page_values(rows, &p);
        assert_eq!(total, 3);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["name"], "Alpha");
        assert_eq!(items[1]["name"], "Beta");
    }

    #[test]
    fn limit_is_capped() {
        let p = parse(&params(&[("pagination[pageSize]", "100000")]), 20).expect("page");
        assert_eq!(p.limit, MAX_LIMIT);
    }
}
