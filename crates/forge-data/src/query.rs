use crate::value::{Statement, Value};

#[derive(Debug, Clone)]
pub struct TableRef(pub String);

#[derive(Debug, Clone)]
pub struct ColumnRef(pub String);

#[derive(Debug, Clone, Copy)]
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
    And(Vec<Condition>),
    Or(Vec<Condition>),
    Not(Box<Condition>),
}

#[derive(Debug, Clone, Copy)]
pub enum SortDirection {
    Asc,
    Desc,
}

#[derive(Debug, Clone)]
pub struct SelectQuery {
    pub table: TableRef,
    pub columns: Vec<ColumnRef>,
    pub filters: Vec<Condition>,
    pub limit: Option<u64>,
}

impl SelectQuery {
    pub fn from(table: impl Into<String>) -> Self {
        Self {
            table: TableRef(table.into()),
            columns: Vec::new(),
            filters: Vec::new(),
            limit: None,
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

    /// Placeholder dialect: emits a descriptive Statement (not real SQL driver).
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
        for (i, f) in self.filters.iter().enumerate() {
            if let Condition::Compare {
                column,
                operator,
                value,
            } = f
            {
                let op = match operator {
                    CompareOperator::Eq => "=",
                    CompareOperator::NotEq => "<>",
                    CompareOperator::Gt => ">",
                    CompareOperator::Gte => ">=",
                    CompareOperator::Lt => "<",
                    CompareOperator::Lte => "<=",
                };
                where_parts.push(format!("{} {} ${}", column.0, op, i + 1));
                params.push(value.clone());
            }
        }
        let mut sql = format!("SELECT {cols} FROM {}", self.table.0);
        if !where_parts.is_empty() {
            sql.push_str(" WHERE ");
            sql.push_str(&where_parts.join(" AND "));
        }
        if let Some(limit) = self.limit {
            sql.push_str(&format!(" LIMIT {limit}"));
        }
        Statement::new(sql, params)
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
}
