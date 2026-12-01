//! Select / condition DTOs shared by runtimes and adapters.

use crate::data::value::{Statement, Value};

#[derive(Debug, Clone)]
pub struct TableRef(pub String);

#[derive(Debug, Clone)]
pub struct ColumnRef(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompareOperator {
    Eq,
    NotEq,
    Gt,
    Gte,
    Lt,
    Lte,
}

#[derive(Debug, Clone)]
pub enum Condition {
    Compare {
        column: ColumnRef,
        operator: CompareOperator,
        value: Value,
    },
    /// Case-sensitive substring / prefix / suffix match via `LIKE` (value already patterned).
    Like {
        column: ColumnRef,
        value: String,
    },
    In {
        column: ColumnRef,
        values: Vec<Value>,
    },
    NotIn {
        column: ColumnRef,
        values: Vec<Value>,
    },
    IsNull {
        column: ColumnRef,
    },
    IsNotNull {
        column: ColumnRef,
    },
    Between {
        column: ColumnRef,
        start: Value,
        end: Value,
    },
    And(Vec<Condition>),
    Or(Vec<Condition>),
    Not(Box<Condition>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortDirection {
    Asc,
    Desc,
}

#[derive(Debug, Clone)]
pub struct OrderBy {
    pub column: ColumnRef,
    pub direction: SortDirection,
}

#[derive(Debug, Clone)]
pub struct SelectQuery {
    pub table: TableRef,
    pub columns: Vec<ColumnRef>,
    pub filters: Vec<Condition>,
    pub order_by: Vec<OrderBy>,
    pub limit: Option<u64>,
    pub offset: Option<u64>,
}

impl SelectQuery {
    pub fn from(table: impl Into<String>) -> Self {
        Self {
            table: TableRef(table.into()),
            columns: Vec::new(),
            filters: Vec::new(),
            order_by: Vec::new(),
            limit: None,
            offset: None,
        }
    }

    pub fn columns(mut self, cols: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.columns = cols.into_iter().map(|c| ColumnRef(c.into())).collect();
        self
    }

    pub fn filter(mut self, cond: Condition) -> Self {
        self.filters.push(cond);
        self
    }

    pub fn order_by(mut self, column: impl Into<String>, direction: SortDirection) -> Self {
        self.order_by.push(OrderBy {
            column: ColumnRef(column.into()),
            direction,
        });
        self
    }

    pub fn limit(mut self, n: u64) -> Self {
        self.limit = Some(n);
        self
    }

    pub fn offset(mut self, n: u64) -> Self {
        self.offset = Some(n);
        self
    }

    /// Compile to a Postgres-style `$n` statement (also used by adapters / Scope injection).
    pub fn compile(&self) -> Statement {
        self.compile_placeholder()
    }

    /// `SELECT COUNT(*) …` with the same WHERE (no ORDER/LIMIT/OFFSET).
    pub fn compile_count(&self) -> Statement {
        let mut params = Vec::new();
        let mut where_parts = Vec::new();
        for f in &self.filters {
            if let Some(part) = compile_condition(f, &mut params) {
                where_parts.push(part);
            }
        }
        let mut sql = format!("SELECT COUNT(*) AS count FROM {}", self.table.0);
        if !where_parts.is_empty() {
            sql.push_str(" WHERE ");
            sql.push_str(&where_parts.join(" AND "));
        }
        Statement::new(sql, params)
    }

    /// Alias kept for older call sites; prefer [`Self::compile`].
    pub fn compile_placeholder(&self) -> Statement {
        let cols = if self.columns.is_empty() {
            "*".into()
        } else {
            self.columns
                .iter()
                .map(|c| c.0.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut params = Vec::new();
        let mut where_parts = Vec::new();
        for f in &self.filters {
            if let Some(part) = compile_condition(f, &mut params) {
                where_parts.push(part);
            }
        }
        let mut sql = format!("SELECT {cols} FROM {}", self.table.0);
        if !where_parts.is_empty() {
            sql.push_str(" WHERE ");
            sql.push_str(&where_parts.join(" AND "));
        }
        if !self.order_by.is_empty() {
            let parts: Vec<String> = self
                .order_by
                .iter()
                .map(|o| {
                    let dir = match o.direction {
                        SortDirection::Asc => "ASC",
                        SortDirection::Desc => "DESC",
                    };
                    format!("{} {dir}", o.column.0)
                })
                .collect();
            sql.push_str(" ORDER BY ");
            sql.push_str(&parts.join(", "));
        }
        if let Some(limit) = self.limit {
            sql.push_str(&format!(" LIMIT {limit}"));
        }
        if let Some(offset) = self.offset {
            sql.push_str(&format!(" OFFSET {offset}"));
        }
        Statement::new(sql, params)
    }
}

fn compare_op(op: CompareOperator) -> &'static str {
    match op {
        CompareOperator::Eq => "=",
        CompareOperator::NotEq => "<>",
        CompareOperator::Gt => ">",
        CompareOperator::Gte => ">=",
        CompareOperator::Lt => "<",
        CompareOperator::Lte => "<=",
    }
}

/// Returns `None` for empty `And` (vacuous true) so callers can omit the clause.
/// Empty `Or` becomes a never-matching compare against a sentinel.
pub fn compile_condition(cond: &Condition, params: &mut Vec<Value>) -> Option<String> {
    match cond {
        Condition::Compare {
            column,
            operator,
            value,
        } => {
            params.push(value.clone());
            let idx = params.len();
            Some(format!("{} {} ${}", column.0, compare_op(*operator), idx))
        }
        Condition::Like { column, value } => {
            params.push(Value::String(value.clone()));
            let idx = params.len();
            Some(format!("{} LIKE ${}", column.0, idx))
        }
        Condition::In { column, values } => {
            if values.is_empty() {
                return Some("(1 = 0)".into());
            }
            let mut placeholders = Vec::with_capacity(values.len());
            for v in values {
                params.push(v.clone());
                placeholders.push(format!("${}", params.len()));
            }
            Some(format!("{} IN ({})", column.0, placeholders.join(", ")))
        }
        Condition::NotIn { column, values } => {
            if values.is_empty() {
                return None; // vacuous true
            }
            let mut placeholders = Vec::with_capacity(values.len());
            for v in values {
                params.push(v.clone());
                placeholders.push(format!("${}", params.len()));
            }
            Some(format!("{} NOT IN ({})", column.0, placeholders.join(", ")))
        }
        Condition::IsNull { column } => Some(format!("{} IS NULL", column.0)),
        Condition::IsNotNull { column } => Some(format!("{} IS NOT NULL", column.0)),
        Condition::Between { column, start, end } => {
            params.push(start.clone());
            let start_idx = params.len();
            params.push(end.clone());
            let end_idx = params.len();
            Some(format!(
                "{} BETWEEN ${} AND ${}",
                column.0, start_idx, end_idx
            ))
        }
        Condition::And(parts) => {
            let compiled: Vec<String> = parts
                .iter()
                .filter_map(|p| compile_condition(p, params))
                .collect();
            match compiled.len() {
                0 => None,
                1 => Some(compiled.into_iter().next().expect("len 1")),
                _ => Some(format!("({})", compiled.join(" AND "))),
            }
        }
        Condition::Or(parts) => {
            let compiled: Vec<String> = parts
                .iter()
                .filter_map(|p| compile_condition(p, params))
                .collect();
            match compiled.len() {
                0 => Some("(1 = 0)".into()),
                1 => Some(compiled.into_iter().next().expect("len 1")),
                _ => Some(format!("({})", compiled.join(" OR "))),
            }
        }
        Condition::Not(inner) => match compile_condition(inner, params) {
            Some(part) => Some(format!("NOT ({part})")),
            None => Some("(1 = 0)".into()),
        },
    }
}

impl Condition {
    pub fn eq(column: impl Into<String>, value: Value) -> Self {
        Self::Compare {
            column: ColumnRef(column.into()),
            operator: CompareOperator::Eq,
            value,
        }
    }

    /// Substring match. `value` is escaped so `%`/`_`/`\` are literal; wrapped in `%…%`.
    pub fn like(column: impl Into<String>, value: impl Into<String>) -> Self {
        Self::Like {
            column: ColumnRef(column.into()),
            value: contains_pattern(&value.into()),
        }
    }

    pub fn in_list(column: impl Into<String>, values: Vec<Value>) -> Self {
        Self::In {
            column: ColumnRef(column.into()),
            values,
        }
    }

    pub fn not_in_list(column: impl Into<String>, values: Vec<Value>) -> Self {
        Self::NotIn {
            column: ColumnRef(column.into()),
            values,
        }
    }

    pub fn is_null(column: impl Into<String>) -> Self {
        Self::IsNull {
            column: ColumnRef(column.into()),
        }
    }

    pub fn is_not_null(column: impl Into<String>) -> Self {
        Self::IsNotNull {
            column: ColumnRef(column.into()),
        }
    }

    pub fn between(column: impl Into<String>, start: Value, end: Value) -> Self {
        Self::Between {
            column: ColumnRef(column.into()),
            start,
            end,
        }
    }
}

/// Escape LIKE metacharacters (Postgres default `\`) without adding wildcards.
pub fn escape_like_metacharacters(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for c in raw.chars() {
        if matches!(c, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

pub fn contains_pattern(raw: &str) -> String {
    format!("%{}%", escape_like_metacharacters(raw))
}

pub fn starts_with_pattern(raw: &str) -> String {
    format!("{}%", escape_like_metacharacters(raw))
}

pub fn ends_with_pattern(raw: &str) -> String {
    format!("%{}", escape_like_metacharacters(raw))
}
