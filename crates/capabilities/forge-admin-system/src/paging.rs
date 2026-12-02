//! Server-side paging / sort / search for admin list endpoints.
//!
//! Accepts the Refine-style params (`_start`/`_end`/`_limit`/`_sort`/`_order`)
//! plus `q` for a case-insensitive substring search across record scalars.
//! This slices server output; stores that can page in SQL should do so later.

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

pub fn parse(params: &BTreeMap<String, String>, default_limit: u64) -> Page {
    let start = params
        .get("_start")
        .or_else(|| params.get("offset"))
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let end = params.get("_end").and_then(|s| s.parse::<u64>().ok());
    let limit = params
        .get("_limit")
        .or_else(|| params.get("limit"))
        .and_then(|s| s.parse().ok())
        .or_else(|| end.map(|e| e.saturating_sub(start)))
        .unwrap_or(default_limit)
        .clamp(1, MAX_LIMIT);
    let sort = params
        .get("_sort")
        .or_else(|| params.get("sort"))
        .cloned()
        .filter(|s| !s.is_empty());
    let desc = params
        .get("_order")
        .or_else(|| params.get("order"))
        .map(|s| s.eq_ignore_ascii_case("desc"))
        .unwrap_or(false);
    let q = params.get("q").cloned().filter(|s| !s.trim().is_empty());
    Page {
        start,
        limit,
        sort,
        desc,
        q,
    }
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
    fn parses_refine_params() {
        let p = parse(&params(&[("_start", "10"), ("_end", "30")]), 20);
        assert_eq!(p.start, 10);
        assert_eq!(p.limit, 20);
        let p = parse(
            &params(&[("_limit", "5"), ("_sort", "name"), ("_order", "desc")]),
            20,
        );
        assert_eq!(p.limit, 5);
        assert_eq!(p.sort.as_deref(), Some("name"));
        assert!(p.desc);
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
                ("_sort", "name"),
                ("_start", "0"),
                ("_limit", "2"),
            ]),
            20,
        );
        let (items, total) = page_values(rows, &p);
        assert_eq!(total, 3);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["name"], "Alpha");
        assert_eq!(items[1]["name"], "Beta");
    }

    #[test]
    fn limit_is_capped() {
        let p = parse(&params(&[("_limit", "100000")]), 20);
        assert_eq!(p.limit, MAX_LIMIT);
    }
}
