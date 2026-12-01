//! Refine / simple-rest query string parsing into an unsecured request.

use forge_data::{FilterExpr, FilterOperator, Pagination, SortDirection, SortSpec, Value};
use std::collections::BTreeMap;
use thiserror::Error;

/// Errors from parsing untrusted Refine-style query parameters.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum QueryParseError {
    #[error("unknown filter operator: {0}")]
    UnknownOperator(String),
    #[error("invalid nested index in query key: {0}")]
    InvalidIndex(String),
    #[error("invalid filter value: {0}")]
    InvalidValue(String),
    #[error("conflicting pagination modes in query")]
    ConflictingPagination,
}

/// Parsed but not yet authorized list request.
#[derive(Debug, Clone, PartialEq)]
pub struct UnsecuredQueryRequest {
    pub resource_id: String,
    pub filters: Vec<FilterExpr>,
    pub sorts: Vec<SortSpec>,
    pub pagination: Option<Pagination>,
    /// Cross-field keyword search (`q`).
    pub search: Option<String>,
}

impl UnsecuredQueryRequest {
    pub fn offset(&self) -> u64 {
        match &self.pagination {
            Some(Pagination::Offset { start, .. }) => *start,
            _ => 0,
        }
    }

    pub fn limit(&self) -> u64 {
        match &self.pagination {
            Some(Pagination::Offset { limit, .. }) => *limit,
            Some(Pagination::Cursor { limit, .. }) => *limit,
            None => 0,
        }
    }

    /// Bridge to the legacy [`crate::UserQuery`] shape used by current providers.
    pub fn into_user_query(self) -> crate::UserQuery {
        let mut q = crate::UserQuery::new(self.resource_id);
        q.offset = self.pagination.as_ref().and_then(|p| match p {
            Pagination::Offset { start, .. } => Some(*start),
            Pagination::Cursor { .. } => None,
        });
        q.limit = self.pagination.as_ref().map(|p| match p {
            Pagination::Offset { limit, .. } | Pagination::Cursor { limit, .. } => *limit,
        });
        if let Some(first) = self.sorts.first() {
            q.sort = Some(first.field.clone());
            q.sort_desc = matches!(first.direction, SortDirection::Desc);
        }
        let _ = self.search; // reserved for Task 3 secure_query wiring

        for expr in self.filters {
            match expr {
                FilterExpr::Compare {
                    field,
                    op: FilterOperator::Contains,
                    value: Value::String(v),
                } => {
                    q.like_filters.insert(field, v);
                }
                FilterExpr::Compare {
                    field,
                    value: Value::String(v),
                    ..
                } => {
                    // Operators beyond eq are secured in Task 3; keep raw value for now.
                    q.filters.insert(field, v);
                }
                _ => {}
            }
        }
        q
    }
}

/// Parse Refine nested filters / sorters / pagination plus legacy simple-rest keys.
pub fn parse_refine_query(
    resource_id: &str,
    params: &BTreeMap<String, String>,
) -> Result<UnsecuredQueryRequest, QueryParseError> {
    let nested_filters = collect_indexed(params, "filters")?;
    let nested_sorters = collect_indexed(params, "sorters")?;
    let has_nested_pagination = params.keys().any(|k| k.starts_with("pagination["));
    let has_legacy_pagination = [
        "_start",
        "_end",
        "_limit",
        "offset",
        "limit",
        "pagination[page]",
        "pagination[pageSize]",
    ]
    .iter()
    .any(|k| params.contains_key(*k));

    // Conflicting: nested page pagination together with legacy _start/_end/offset/limit.
    let has_page_pagination =
        params.contains_key("pagination[page]") || params.contains_key("pagination[pageSize]");
    let has_range_pagination = ["_start", "_end", "offset", "limit", "_limit"]
        .iter()
        .any(|k| params.contains_key(*k));
    if has_page_pagination && has_range_pagination {
        return Err(QueryParseError::ConflictingPagination);
    }
    let _ = (has_nested_pagination, has_legacy_pagination);

    let mut filters = Vec::new();
    if !nested_filters.is_empty() {
        for (_idx, fields) in nested_filters {
            filters.push(parse_nested_filter(&fields)?);
        }
    } else {
        filters.extend(parse_flat_filters(params)?);
    }

    let mut sorts = Vec::new();
    if !nested_sorters.is_empty() {
        for (_idx, fields) in nested_sorters {
            let field = fields
                .get("field")
                .cloned()
                .ok_or_else(|| QueryParseError::InvalidValue("sorters missing field".into()))?;
            let direction = match fields.get("order").map(|s| s.as_str()).unwrap_or("asc") {
                "desc" | "DESC" | "Desc" => SortDirection::Desc,
                "asc" | "ASC" | "Asc" => SortDirection::Asc,
                other => {
                    return Err(QueryParseError::InvalidValue(format!(
                        "invalid sorter order: {other}"
                    )))
                }
            };
            sorts.push(SortSpec { field, direction });
        }
    } else if let Some(field) = params.get("_sort").or_else(|| params.get("sort")) {
        let direction = params
            .get("_order")
            .or_else(|| params.get("order"))
            .map(|s| s.eq_ignore_ascii_case("desc"))
            .unwrap_or(false);
        sorts.push(SortSpec {
            field: field.clone(),
            direction: if direction {
                SortDirection::Desc
            } else {
                SortDirection::Asc
            },
        });
    }

    let pagination = parse_pagination(params)?;

    let search = params
        .get("q")
        .cloned()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    Ok(UnsecuredQueryRequest {
        resource_id: resource_id.to_string(),
        filters,
        sorts,
        pagination,
        search,
    })
}

fn parse_pagination(
    params: &BTreeMap<String, String>,
) -> Result<Option<Pagination>, QueryParseError> {
    if params.contains_key("pagination[page]") || params.contains_key("pagination[pageSize]") {
        let page = parse_u64_opt(params.get("pagination[page]"))?
            .unwrap_or(1)
            .max(1);
        let page_size = parse_u64_opt(params.get("pagination[pageSize]"))?.unwrap_or(10);
        let start = page.saturating_sub(1).saturating_mul(page_size);
        return Ok(Some(Pagination::Offset {
            start,
            limit: page_size,
        }));
    }

    let start = parse_u64_opt(params.get("_start").or_else(|| params.get("offset")))?;
    let end = parse_u64_opt(params.get("_end"))?;
    let limit = parse_u64_opt(params.get("_limit").or_else(|| params.get("limit")))?;

    let limit = match (start, end, limit) {
        (Some(s), Some(e), _) if e >= s => Some(e - s),
        (_, _, Some(l)) => Some(l),
        (Some(_), None, None) => None,
        _ => limit,
    };

    if start.is_none() && limit.is_none() {
        return Ok(None);
    }

    Ok(Some(Pagination::Offset {
        start: start.unwrap_or(0),
        limit: limit.unwrap_or(0),
    }))
}

fn parse_flat_filters(
    params: &BTreeMap<String, String>,
) -> Result<Vec<FilterExpr>, QueryParseError> {
    const RESERVED: &[&str] = &[
        "_start",
        "_end",
        "_limit",
        "_sort",
        "_order",
        "offset",
        "limit",
        "sort",
        "order",
        "q",
        "pagination[page]",
        "pagination[pageSize]",
    ];

    let mut out = Vec::new();
    for (k, v) in params {
        if RESERVED.iter().any(|r| r == k) {
            continue;
        }
        if k.starts_with("filters[") || k.starts_with("sorters[") || k.starts_with("pagination[") {
            continue;
        }
        if let Some(field) = k.strip_suffix("_contains") {
            if field.is_empty() {
                return Err(QueryParseError::InvalidValue(
                    "empty field for _contains".into(),
                ));
            }
            out.push(FilterExpr::contains(field, v.clone()));
        } else {
            out.push(FilterExpr::compare(
                k.clone(),
                FilterOperator::Eq,
                Value::String(v.clone()),
            ));
        }
    }
    Ok(out)
}

fn parse_nested_filter(fields: &BTreeMap<String, String>) -> Result<FilterExpr, QueryParseError> {
    let field = fields
        .get("field")
        .cloned()
        .ok_or_else(|| QueryParseError::InvalidValue("filter missing field".into()))?;
    let op_raw = fields
        .get("operator")
        .cloned()
        .ok_or_else(|| QueryParseError::InvalidValue("filter missing operator".into()))?;
    let op = parse_operator(&op_raw)?;
    let value = fields.get("value").cloned().unwrap_or_default();

    match op {
        FilterOperator::IsNull => Ok(FilterExpr::is_null(field)),
        FilterOperator::IsNotNull => Ok(FilterExpr::is_not_null(field)),
        FilterOperator::In => Ok(FilterExpr::is_in(field, parse_list_value(&value)?)),
        FilterOperator::NotIn => Ok(FilterExpr::not_in(field, parse_list_value(&value)?)),
        FilterOperator::Between | FilterOperator::DateRange => {
            let values = parse_list_value(&value)?;
            if values.len() != 2 {
                return Err(QueryParseError::InvalidValue(format!(
                    "{op_raw} requires two values"
                )));
            }
            if op == FilterOperator::DateRange {
                Ok(FilterExpr::date_range(
                    field,
                    values[0].clone(),
                    values[1].clone(),
                ))
            } else {
                Ok(FilterExpr::between(
                    field,
                    values[0].clone(),
                    values[1].clone(),
                ))
            }
        }
        FilterOperator::StartsWith => Ok(FilterExpr::starts_with(field, value)),
        FilterOperator::EndsWith => Ok(FilterExpr::ends_with(field, value)),
        FilterOperator::Contains => Ok(FilterExpr::contains(field, value)),
        other => Ok(FilterExpr::compare(field, other, Value::String(value))),
    }
}

fn parse_operator(raw: &str) -> Result<FilterOperator, QueryParseError> {
    match raw.to_ascii_lowercase().as_str() {
        "eq" | "eqs" => Ok(FilterOperator::Eq),
        "ne" | "neq" => Ok(FilterOperator::Ne),
        "gt" => Ok(FilterOperator::Gt),
        "gte" => Ok(FilterOperator::Gte),
        "lt" => Ok(FilterOperator::Lt),
        "lte" => Ok(FilterOperator::Lte),
        "in" => Ok(FilterOperator::In),
        "nin" | "notin" | "not_in" => Ok(FilterOperator::NotIn),
        "null" | "isnull" | "is_null" => Ok(FilterOperator::IsNull),
        "nnull" | "isnotnull" | "is_not_null" => Ok(FilterOperator::IsNotNull),
        "startswith" | "starts_with" | "start" => Ok(FilterOperator::StartsWith),
        "endswith" | "ends_with" | "end" => Ok(FilterOperator::EndsWith),
        "contains" | "containss" => Ok(FilterOperator::Contains),
        "between" => Ok(FilterOperator::Between),
        "date_range" | "daterange" => Ok(FilterOperator::DateRange),
        other => Err(QueryParseError::UnknownOperator(other.to_string())),
    }
}

fn parse_list_value(raw: &str) -> Result<Vec<Value>, QueryParseError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    if trimmed.starts_with('[') {
        let parsed: serde_json::Value = serde_json::from_str(trimmed)
            .map_err(|e| QueryParseError::InvalidValue(e.to_string()))?;
        let arr = parsed
            .as_array()
            .ok_or_else(|| QueryParseError::InvalidValue("expected JSON array".into()))?;
        return Ok(arr
            .iter()
            .map(|v| match v {
                serde_json::Value::String(s) => Value::String(s.clone()),
                serde_json::Value::Number(n) => {
                    if let Some(i) = n.as_i64() {
                        Value::I64(i)
                    } else if let Some(f) = n.as_f64() {
                        Value::F64(f)
                    } else {
                        Value::String(n.to_string())
                    }
                }
                serde_json::Value::Bool(b) => Value::Bool(*b),
                serde_json::Value::Null => Value::Null,
                other => Value::Json(other.clone()),
            })
            .collect());
    }
    Ok(trimmed
        .split(',')
        .map(|s| Value::String(s.trim().to_string()))
        .filter(|v| match v {
            Value::String(s) => !s.is_empty(),
            _ => true,
        })
        .collect())
}

fn parse_u64_opt(raw: Option<&String>) -> Result<Option<u64>, QueryParseError> {
    match raw {
        None => Ok(None),
        Some(s) if s.is_empty() => Ok(None),
        Some(s) => s
            .parse::<u64>()
            .map(Some)
            .map_err(|_| QueryParseError::InvalidValue(format!("invalid u64: {s}"))),
    }
}

/// Collect `prefix[i][field]=value` into ordered index → field map.
fn collect_indexed(
    params: &BTreeMap<String, String>,
    prefix: &str,
) -> Result<BTreeMap<usize, BTreeMap<String, String>>, QueryParseError> {
    let head = format!("{prefix}[");
    let mut out: BTreeMap<usize, BTreeMap<String, String>> = BTreeMap::new();
    for (key, value) in params {
        if !key.starts_with(&head) {
            continue;
        }
        let rest = &key[head.len()..];
        let (idx_str, after) = rest
            .split_once(']')
            .ok_or_else(|| QueryParseError::InvalidIndex(key.clone()))?;
        let idx: usize = idx_str
            .parse()
            .map_err(|_| QueryParseError::InvalidIndex(key.clone()))?;
        let field = after
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .ok_or_else(|| QueryParseError::InvalidIndex(key.clone()))?;
        if field.is_empty() {
            return Err(QueryParseError::InvalidIndex(key.clone()));
        }
        out.entry(idx)
            .or_default()
            .insert(field.to_string(), value.clone());
    }
    Ok(out)
}
