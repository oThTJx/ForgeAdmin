//! Query compilation helpers on top of contract DTOs.

use crate::error::{DataError, DataResult};
use forge_contracts::data::{
    contains_pattern, ends_with_pattern, starts_with_pattern, FilterExpr, FilterOperator,
    Pagination, Projection, QueryPlan, Value,
};

pub use forge_contracts::data::{
    compile_condition, escape_like_metacharacters, ColumnRef, CompareOperator, Condition, OrderBy,
    SelectQuery, SortDirection, TableRef,
};

/// Compile a typed [`QueryPlan`] into a [`SelectQuery`] against `table`.
///
/// Does not resolve fields or apply authorization — callers must supply a secured plan.
pub fn compile_query_plan(table: &str, plan: &QueryPlan) -> DataResult<SelectQuery> {
    let mut query = SelectQuery::from(table);

    match &plan.projection {
        Projection::All => {}
        Projection::Fields(fields) => {
            query = query.columns(fields.clone());
        }
    }

    for expr in &plan.filters {
        query = query.filter(filter_to_condition(expr)?);
    }

    for sort in &plan.sort {
        query = query.order_by(sort.field.clone(), sort.direction);
    }

    if let Some(pagination) = &plan.pagination {
        match pagination {
            Pagination::Offset { start, limit } => {
                query = query.offset(*start).limit(*limit);
            }
            Pagination::Cursor { limit, .. } => {
                // Cursor materialization is adapter-specific; apply limit only.
                query = query.limit(*limit);
            }
        }
    }

    Ok(query)
}

fn filter_to_condition(expr: &FilterExpr) -> DataResult<Condition> {
    match expr {
        FilterExpr::Compare { field, op, value } => match op {
            FilterOperator::Eq => Ok(Condition::Compare {
                column: ColumnRef(field.clone()),
                operator: CompareOperator::Eq,
                value: value.clone(),
            }),
            FilterOperator::Ne => Ok(Condition::Compare {
                column: ColumnRef(field.clone()),
                operator: CompareOperator::NotEq,
                value: value.clone(),
            }),
            FilterOperator::Gt => Ok(Condition::Compare {
                column: ColumnRef(field.clone()),
                operator: CompareOperator::Gt,
                value: value.clone(),
            }),
            FilterOperator::Gte => Ok(Condition::Compare {
                column: ColumnRef(field.clone()),
                operator: CompareOperator::Gte,
                value: value.clone(),
            }),
            FilterOperator::Lt => Ok(Condition::Compare {
                column: ColumnRef(field.clone()),
                operator: CompareOperator::Lt,
                value: value.clone(),
            }),
            FilterOperator::Lte => Ok(Condition::Compare {
                column: ColumnRef(field.clone()),
                operator: CompareOperator::Lte,
                value: value.clone(),
            }),
            FilterOperator::IsNull => Ok(Condition::IsNull {
                column: ColumnRef(field.clone()),
            }),
            FilterOperator::IsNotNull => Ok(Condition::IsNotNull {
                column: ColumnRef(field.clone()),
            }),
            FilterOperator::StartsWith => {
                let raw = value_as_string(value)?;
                Ok(Condition::Like {
                    column: ColumnRef(field.clone()),
                    value: starts_with_pattern(&raw),
                })
            }
            FilterOperator::EndsWith => {
                let raw = value_as_string(value)?;
                Ok(Condition::Like {
                    column: ColumnRef(field.clone()),
                    value: ends_with_pattern(&raw),
                })
            }
            FilterOperator::Contains => {
                let raw = value_as_string(value)?;
                Ok(Condition::Like {
                    column: ColumnRef(field.clone()),
                    value: contains_pattern(&raw),
                })
            }
            other => Err(DataError::Message(format!(
                "operator {other:?} requires CompareMany"
            ))),
        },
        FilterExpr::CompareMany { field, op, values } => match op {
            FilterOperator::In => Ok(Condition::In {
                column: ColumnRef(field.clone()),
                values: values.clone(),
            }),
            FilterOperator::NotIn => Ok(Condition::NotIn {
                column: ColumnRef(field.clone()),
                values: values.clone(),
            }),
            FilterOperator::Between | FilterOperator::DateRange => {
                if values.len() != 2 {
                    return Err(DataError::Message(format!(
                        "{op:?} requires exactly 2 values"
                    )));
                }
                Ok(Condition::Between {
                    column: ColumnRef(field.clone()),
                    start: values[0].clone(),
                    end: values[1].clone(),
                })
            }
            other => Err(DataError::Message(format!(
                "operator {other:?} is not a multi-value predicate"
            ))),
        },
        FilterExpr::And(parts) => {
            let mut out = Vec::with_capacity(parts.len());
            for part in parts {
                out.push(filter_to_condition(part)?);
            }
            Ok(Condition::And(out))
        }
        FilterExpr::Or(parts) => {
            let mut out = Vec::with_capacity(parts.len());
            for part in parts {
                out.push(filter_to_condition(part)?);
            }
            Ok(Condition::Or(out))
        }
        FilterExpr::Not(inner) => Ok(Condition::Not(Box::new(filter_to_condition(inner)?))),
    }
}

fn value_as_string(value: &Value) -> DataResult<String> {
    match value {
        Value::String(s) => Ok(s.clone()),
        other => Err(DataError::Message(format!(
            "expected string value, got {other:?}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn like_compiles_with_escaped_parameter() {
        let sql = SelectQuery::from("notes")
            .filter(Condition::like("title", "50%_off\\"))
            .compile();
        assert!(sql.sql.contains("title LIKE $1"), "{}", sql.sql);
        assert_eq!(
            sql.parameters,
            vec![Value::String("%50\\%\\_off\\\\%".into())]
        );
    }
}
