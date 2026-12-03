//! Typed filter AST (authorization-neutral).

use crate::data::value::Value;

/// Comparison / predicate operators for [`FilterExpr`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterOperator {
    Eq,
    Ne,
    Gt,
    Gte,
    Lt,
    Lte,
    In,
    NotIn,
    IsNull,
    IsNotNull,
    StartsWith,
    EndsWith,
    Contains,
    Between,
    DateRange,
}

/// Authorization-neutral filter tree. Field resolution and ACL happen upstream.
#[derive(Debug, Clone, PartialEq)]
pub enum FilterExpr {
    /// Single-value comparison / string match / null check.
    Compare {
        field: String,
        op: FilterOperator,
        value: Value,
    },
    /// Multi-value ops: `In`/`NotIn` (n≥0), `Between`/`DateRange` (exactly 2).
    CompareMany {
        field: String,
        op: FilterOperator,
        values: Vec<Value>,
    },
    And(Vec<FilterExpr>),
    Or(Vec<FilterExpr>),
    Not(Box<FilterExpr>),
}

impl FilterExpr {
    pub fn compare(field: impl Into<String>, op: FilterOperator, value: Value) -> Self {
        Self::Compare {
            field: field.into(),
            op,
            value,
        }
    }

    pub fn is_in(field: impl Into<String>, values: Vec<Value>) -> Self {
        Self::CompareMany {
            field: field.into(),
            op: FilterOperator::In,
            values,
        }
    }

    pub fn not_in(field: impl Into<String>, values: Vec<Value>) -> Self {
        Self::CompareMany {
            field: field.into(),
            op: FilterOperator::NotIn,
            values,
        }
    }

    pub fn is_null(field: impl Into<String>) -> Self {
        Self::Compare {
            field: field.into(),
            op: FilterOperator::IsNull,
            value: Value::Null,
        }
    }

    pub fn is_not_null(field: impl Into<String>) -> Self {
        Self::Compare {
            field: field.into(),
            op: FilterOperator::IsNotNull,
            value: Value::Null,
        }
    }

    pub fn starts_with(field: impl Into<String>, prefix: impl Into<String>) -> Self {
        Self::Compare {
            field: field.into(),
            op: FilterOperator::StartsWith,
            value: Value::String(prefix.into()),
        }
    }

    pub fn ends_with(field: impl Into<String>, suffix: impl Into<String>) -> Self {
        Self::Compare {
            field: field.into(),
            op: FilterOperator::EndsWith,
            value: Value::String(suffix.into()),
        }
    }

    pub fn contains(field: impl Into<String>, needle: impl Into<String>) -> Self {
        Self::Compare {
            field: field.into(),
            op: FilterOperator::Contains,
            value: Value::String(needle.into()),
        }
    }

    pub fn between(field: impl Into<String>, start: Value, end: Value) -> Self {
        Self::CompareMany {
            field: field.into(),
            op: FilterOperator::Between,
            values: vec![start, end],
        }
    }

    pub fn date_range(field: impl Into<String>, start: Value, end: Value) -> Self {
        Self::CompareMany {
            field: field.into(),
            op: FilterOperator::DateRange,
            values: vec![start, end],
        }
    }

    pub fn and(parts: Vec<FilterExpr>) -> Self {
        Self::And(parts)
    }

    pub fn or(parts: Vec<FilterExpr>) -> Self {
        Self::Or(parts)
    }
}

impl std::ops::Not for FilterExpr {
    type Output = Self;

    fn not(self) -> Self::Output {
        Self::Not(Box::new(self))
    }
}
