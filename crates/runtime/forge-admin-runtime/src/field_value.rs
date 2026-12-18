//! Field-type-aware coercion of untrusted query values.

use crate::query_params::QueryParseError;
use forge_contracts::admin::FieldKind;
use forge_data::{FilterExpr, FilterOperator, Value};

/// Parses and validates filter values against a declared [`FieldKind`].
pub struct FieldValueParser;

impl FieldValueParser {
    pub fn parse_scalar(kind: FieldKind, raw: &Value) -> Result<Value, QueryParseError> {
        match kind {
            FieldKind::Text => Ok(Value::String(value_as_display(raw))),
            // Identifier-ish strings: parsed and compared as text.
            FieldKind::Uuid | FieldKind::Enum => Ok(Value::String(value_as_display(raw))),
            FieldKind::Int => parse_i64(raw).map(Value::I64),
            // `Decimal` is numeric everywhere else in the contracts
            // (`default_matches_kind`, OpenAPI/MCP schema), so it coerces as a
            // number here rather than as text.
            FieldKind::Float | FieldKind::Decimal => parse_f64(raw).map(Value::F64),
            FieldKind::Bool => parse_bool(raw).map(Value::Bool),
            FieldKind::Timestamp | FieldKind::Date => Ok(Value::String(value_as_display(raw))),
            FieldKind::Json => parse_json(raw),
        }
    }

    pub fn coerce_expr(kind: FieldKind, expr: FilterExpr) -> Result<FilterExpr, QueryParseError> {
        match expr {
            FilterExpr::Compare { field, op, value } => {
                ensure_operator(kind, op)?;
                let value = match op {
                    FilterOperator::IsNull | FilterOperator::IsNotNull => Value::Null,
                    FilterOperator::StartsWith
                    | FilterOperator::EndsWith
                    | FilterOperator::Contains => Value::String(value_as_display(&value)),
                    _ => Self::parse_scalar(kind, &value)?,
                };
                Ok(FilterExpr::Compare { field, op, value })
            }
            FilterExpr::CompareMany { field, op, values } => {
                ensure_operator(kind, op)?;
                let values = values
                    .into_iter()
                    .map(|v| Self::parse_scalar(kind, &v))
                    .collect::<Result<Vec<_>, _>>()?;
                if matches!(op, FilterOperator::Between | FilterOperator::DateRange)
                    && values.len() != 2
                {
                    return Err(QueryParseError::InvalidValue(format!(
                        "{op:?} requires exactly two values"
                    )));
                }
                Ok(FilterExpr::CompareMany { field, op, values })
            }
            FilterExpr::And(parts) => Ok(FilterExpr::And(
                parts
                    .into_iter()
                    .map(|p| Self::coerce_expr(kind, p))
                    .collect::<Result<Vec<_>, _>>()?,
            )),
            FilterExpr::Or(parts) => Ok(FilterExpr::Or(
                parts
                    .into_iter()
                    .map(|p| Self::coerce_expr(kind, p))
                    .collect::<Result<Vec<_>, _>>()?,
            )),
            FilterExpr::Not(inner) => {
                Ok(FilterExpr::Not(Box::new(Self::coerce_expr(kind, *inner)?)))
            }
        }
    }

    /// Coerce a leaf filter using the kind of its target field.
    pub fn coerce_leaf(
        kind_of: &dyn Fn(&str) -> FieldKind,
        expr: FilterExpr,
    ) -> Result<FilterExpr, QueryParseError> {
        match expr {
            FilterExpr::Compare { field, op, value } => {
                let kind = kind_of(&field);
                Self::coerce_expr(kind, FilterExpr::Compare { field, op, value })
            }
            FilterExpr::CompareMany { field, op, values } => {
                let kind = kind_of(&field);
                Self::coerce_expr(kind, FilterExpr::CompareMany { field, op, values })
            }
            FilterExpr::And(parts) => Ok(FilterExpr::And(
                parts
                    .into_iter()
                    .map(|p| Self::coerce_leaf(kind_of, p))
                    .collect::<Result<Vec<_>, _>>()?,
            )),
            FilterExpr::Or(parts) => Ok(FilterExpr::Or(
                parts
                    .into_iter()
                    .map(|p| Self::coerce_leaf(kind_of, p))
                    .collect::<Result<Vec<_>, _>>()?,
            )),
            FilterExpr::Not(inner) => Ok(FilterExpr::Not(Box::new(Self::coerce_leaf(
                kind_of, *inner,
            )?))),
        }
    }
}

fn ensure_operator(kind: FieldKind, op: FilterOperator) -> Result<(), QueryParseError> {
    let ok = match kind {
        FieldKind::Text | FieldKind::Uuid | FieldKind::Enum => matches!(
            op,
            FilterOperator::Eq
                | FilterOperator::Ne
                | FilterOperator::In
                | FilterOperator::NotIn
                | FilterOperator::IsNull
                | FilterOperator::IsNotNull
                | FilterOperator::StartsWith
                | FilterOperator::EndsWith
                | FilterOperator::Contains
        ),
        FieldKind::Int | FieldKind::Float | FieldKind::Decimal => matches!(
            op,
            FilterOperator::Eq
                | FilterOperator::Ne
                | FilterOperator::Gt
                | FilterOperator::Gte
                | FilterOperator::Lt
                | FilterOperator::Lte
                | FilterOperator::In
                | FilterOperator::NotIn
                | FilterOperator::IsNull
                | FilterOperator::IsNotNull
                | FilterOperator::Between
        ),
        FieldKind::Bool => matches!(
            op,
            FilterOperator::Eq
                | FilterOperator::Ne
                | FilterOperator::IsNull
                | FilterOperator::IsNotNull
        ),
        FieldKind::Timestamp | FieldKind::Date => matches!(
            op,
            FilterOperator::Eq
                | FilterOperator::Ne
                | FilterOperator::Gt
                | FilterOperator::Gte
                | FilterOperator::Lt
                | FilterOperator::Lte
                | FilterOperator::IsNull
                | FilterOperator::IsNotNull
                | FilterOperator::Between
                | FilterOperator::DateRange
        ),
        FieldKind::Json => matches!(
            op,
            FilterOperator::Eq | FilterOperator::IsNull | FilterOperator::IsNotNull
        ),
    };
    if ok {
        Ok(())
    } else {
        Err(QueryParseError::InvalidValue(format!(
            "operator {op:?} is not supported for field kind {kind:?}"
        )))
    }
}

fn value_as_display(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::I64(n) => n.to_string(),
        Value::F64(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Null => String::new(),
        Value::Json(v) => v.to_string(),
    }
}

fn parse_i64(value: &Value) -> Result<i64, QueryParseError> {
    match value {
        Value::I64(n) => Ok(*n),
        Value::F64(n) if n.fract() == 0.0 && *n >= i64::MIN as f64 && *n <= i64::MAX as f64 => {
            Ok(*n as i64)
        }
        Value::String(s) => s
            .parse::<i64>()
            .map_err(|_| QueryParseError::InvalidValue(format!("invalid integer: {s}"))),
        other => Err(QueryParseError::InvalidValue(format!(
            "expected integer, got {other:?}"
        ))),
    }
}

fn parse_f64(value: &Value) -> Result<f64, QueryParseError> {
    match value {
        Value::F64(n) => Ok(*n),
        Value::I64(n) => Ok(*n as f64),
        Value::String(s) => s
            .parse::<f64>()
            .map_err(|_| QueryParseError::InvalidValue(format!("invalid float: {s}"))),
        other => Err(QueryParseError::InvalidValue(format!(
            "expected float, got {other:?}"
        ))),
    }
}

fn parse_bool(value: &Value) -> Result<bool, QueryParseError> {
    match value {
        Value::Bool(b) => Ok(*b),
        Value::I64(0) => Ok(false),
        Value::I64(1) => Ok(true),
        Value::String(s) => match s.to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" => Ok(true),
            "false" | "0" | "no" => Ok(false),
            other => Err(QueryParseError::InvalidValue(format!(
                "invalid boolean: {other}"
            ))),
        },
        other => Err(QueryParseError::InvalidValue(format!(
            "expected boolean, got {other:?}"
        ))),
    }
}

fn parse_json(value: &Value) -> Result<Value, QueryParseError> {
    match value {
        Value::Json(v) => Ok(Value::Json(v.clone())),
        Value::String(s) => serde_json::from_str(s)
            .map(Value::Json)
            .map_err(|e| QueryParseError::InvalidValue(e.to_string())),
        Value::I64(n) => Ok(Value::Json(serde_json::json!(n))),
        Value::F64(n) => Ok(Value::Json(serde_json::json!(n))),
        Value::Bool(b) => Ok(Value::Json(serde_json::json!(b))),
        Value::Null => Ok(Value::Json(serde_json::Value::Null)),
    }
}

/// Evaluate a secured filter against a JSON record (memory providers).
pub fn record_matches_filter(data: &serde_json::Value, expr: &FilterExpr) -> bool {
    match expr {
        FilterExpr::And(parts) => parts.iter().all(|p| record_matches_filter(data, p)),
        FilterExpr::Or(parts) => {
            if parts.is_empty() {
                false
            } else {
                parts.iter().any(|p| record_matches_filter(data, p))
            }
        }
        FilterExpr::Not(inner) => !record_matches_filter(data, inner),
        FilterExpr::Compare { field, op, value } => {
            let actual = data.get(field);
            match op {
                FilterOperator::IsNull => actual.is_none_or(|v| v.is_null()),
                FilterOperator::IsNotNull => actual.is_some_and(|v| !v.is_null()),
                FilterOperator::Eq => json_equals(actual, value),
                FilterOperator::Ne => !json_equals(actual, value),
                FilterOperator::Gt => compare_ord(actual, value).is_some_and(|o| o.is_gt()),
                FilterOperator::Gte => compare_ord(actual, value).is_some_and(|o| o.is_ge()),
                FilterOperator::Lt => compare_ord(actual, value).is_some_and(|o| o.is_lt()),
                FilterOperator::Lte => compare_ord(actual, value).is_some_and(|o| o.is_le()),
                FilterOperator::StartsWith => {
                    json_as_str(actual).is_some_and(|s| s.starts_with(&value_as_display(value)))
                }
                FilterOperator::EndsWith => {
                    json_as_str(actual).is_some_and(|s| s.ends_with(&value_as_display(value)))
                }
                FilterOperator::Contains => {
                    let needle = value_as_display(value).to_ascii_lowercase();
                    json_as_str(actual).is_some_and(|s| s.to_ascii_lowercase().contains(&needle))
                }
                _ => false,
            }
        }
        FilterExpr::CompareMany { field, op, values } => {
            let actual = data.get(field);
            match op {
                FilterOperator::In => values.iter().any(|v| json_equals(actual, v)),
                FilterOperator::NotIn => !values.iter().any(|v| json_equals(actual, v)),
                FilterOperator::Between | FilterOperator::DateRange if values.len() == 2 => {
                    compare_ord(actual, &values[0]).is_some_and(|o| o.is_ge())
                        && compare_ord(actual, &values[1]).is_some_and(|o| o.is_le())
                }
                _ => false,
            }
        }
    }
}

fn json_as_str(value: Option<&serde_json::Value>) -> Option<&str> {
    value.and_then(|v| v.as_str())
}

fn json_equals(actual: Option<&serde_json::Value>, expected: &Value) -> bool {
    let Some(actual) = actual else {
        return matches!(expected, Value::Null);
    };
    match expected {
        Value::Null => actual.is_null(),
        Value::Bool(b) => {
            actual.as_bool() == Some(*b)
                || actual
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case(if *b { "true" } else { "false" }))
        }
        Value::I64(n) => {
            actual.as_i64() == Some(*n)
                || actual
                    .as_f64()
                    .is_some_and(|f| f.fract() == 0.0 && f as i64 == *n)
                || actual.as_str() == Some(&n.to_string())
        }
        Value::F64(n) => {
            actual.as_f64() == Some(*n)
                || actual.as_i64().is_some_and(|i| i as f64 == *n)
                || actual.as_str() == Some(&n.to_string())
        }
        Value::String(s) => match actual {
            serde_json::Value::String(a) => a == s,
            serde_json::Value::Bool(b) => (*b && s == "true") || (!*b && s == "false"),
            serde_json::Value::Number(n) => n.to_string() == *s,
            other => other.to_string().trim_matches('"') == *s,
        },
        Value::Json(v) => actual == v,
    }
}

fn compare_ord(actual: Option<&serde_json::Value>, expected: &Value) -> Option<std::cmp::Ordering> {
    let actual = actual?;
    match expected {
        Value::I64(n) => actual
            .as_i64()
            .or_else(|| actual.as_f64().map(|f| f as i64))
            .or_else(|| actual.as_str().and_then(|s| s.parse().ok()))
            .map(|a| a.cmp(n)),
        Value::F64(n) => actual
            .as_f64()
            .or_else(|| actual.as_i64().map(|i| i as f64))
            .or_else(|| actual.as_str().and_then(|s| s.parse().ok()))
            .and_then(|a| a.partial_cmp(n)),
        Value::String(s) => actual.as_str().map(|a| a.cmp(s.as_str())),
        _ => None,
    }
}
