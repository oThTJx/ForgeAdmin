//! Canonical list query string parsing into an unsecured request.

use forge_data::{FilterExpr, FilterOperator, Pagination, SortDirection, SortSpec, Value};
use std::collections::BTreeMap;
use thiserror::Error;

/// Errors from parsing untrusted list query parameters.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum QueryParseError {
    #[error("unknown filter operator: {0}")]
    UnknownOperator(String),
    #[error("invalid nested index in query key: {0}")]
    InvalidIndex(String),
    #[error("invalid filter value: {0}")]
    InvalidValue(String),
    #[error("unsupported list query parameter: {0}")]
    UnsupportedParameter(String),
    #[error("invalid pagination page size")]
    InvalidPageSize,
}

/// Canonical page request shared by CRUD and custom list endpoints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageRequest {
    pub page: u64,
    pub page_size: u64,
}

impl PageRequest {
    pub fn offset(self) -> u64 {
        self.page.saturating_sub(1).saturating_mul(self.page_size)
    }
}

pub const PAGE_PARAM: &str = "pagination[page]";
pub const PAGE_SIZE_PARAM: &str = "pagination[pageSize]";

const REJECTED_PAGE_KEYS: &[&str] = &["_start", "_end", "_limit", "offset", "limit", "start"];
const REJECTED_SORT_KEYS: &[&str] = &["_sort", "_order", "sort", "order"];

/// Reject non-canonical pagination and sort aliases (canonical keys only).
pub fn reject_unsupported_list_aliases(
    params: &BTreeMap<String, String>,
) -> Result<(), QueryParseError> {
    for key in REJECTED_PAGE_KEYS.iter().chain(REJECTED_SORT_KEYS.iter()) {
        if params.contains_key(*key) {
            return Err(QueryParseError::UnsupportedParameter((*key).to_string()));
        }
    }
    Ok(())
}

/// Parse canonical `pagination[page]` / `pagination[pageSize]`.
pub fn parse_page_request(
    params: &BTreeMap<String, String>,
    default_page_size: u64,
    max_page_size: u64,
) -> Result<PageRequest, QueryParseError> {
    reject_unsupported_list_aliases(params)?;
    let default_page_size = default_page_size.clamp(1, max_page_size.max(1));
    let page = parse_u64_opt(params.get(PAGE_PARAM))?.unwrap_or(1).max(1);
    let page_size = parse_u64_opt(params.get(PAGE_SIZE_PARAM))?.unwrap_or(default_page_size);
    if page_size == 0 {
        return Err(QueryParseError::InvalidPageSize);
    }
    Ok(PageRequest {
        page,
        page_size: page_size.min(max_page_size.max(1)),
    })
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

    /// Bridge to the provider list-query shape.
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
        q.search = self.search;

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

/// Parse the canonical list query:
/// `pagination[page]`, `pagination[pageSize]`, `sorters[i][field|order]`,
/// `filters[i][field|operator|value]`, and `q`.
pub fn parse_list_query(
    resource_id: &str,
    params: &BTreeMap<String, String>,
) -> Result<UnsecuredQueryRequest, QueryParseError> {
    reject_unknown_parameters(params)?;
    reject_unsupported_list_aliases(params)?;

    let nested_filters = collect_indexed(params, "filters")?;
    let nested_sorters = collect_indexed(params, "sorters")?;

    let mut filters = Vec::new();
    for (_idx, fields) in nested_filters {
        filters.push(parse_nested_filter(&fields)?);
    }

    let mut sorts = Vec::new();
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

    let pagination = if params.contains_key(PAGE_PARAM) || params.contains_key(PAGE_SIZE_PARAM) {
        Some(
            parse_page_request(params, 20, crate::MAX_LIST_PAGE_SIZE).map(|page| {
                Pagination::Offset {
                    start: page.offset(),
                    limit: page.page_size,
                }
            })?,
        )
    } else {
        None
    };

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

fn reject_unknown_parameters(params: &BTreeMap<String, String>) -> Result<(), QueryParseError> {
    for key in params.keys() {
        let allowed = key == "q"
            || key == PAGE_PARAM
            || key == PAGE_SIZE_PARAM
            || key.starts_with("filters[")
            || key.starts_with("sorters[");
        if !allowed {
            return Err(QueryParseError::UnsupportedParameter(key.clone()));
        }
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyword_search_survives_the_provider_bridge() {
        let params = BTreeMap::from([("q".to_string(), "alice".to_string())]);
        let parsed = parse_list_query("users", &params).expect("query");
        let query = parsed.into_user_query();
        assert_eq!(query.search.as_deref(), Some("alice"));
    }
}
