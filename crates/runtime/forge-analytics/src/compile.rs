//! Compile MetricDescriptor + MetricQuery into parameterized SQL + hash.

use forge_contracts::analytics::{AnalyticsError, AnalyticsResult, MetricAgg, MetricDescriptor, MetricQuery};
use serde_json::Value;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

const MAX_ROWS: u64 = 10_000;

#[derive(Debug, Clone, PartialEq)]
pub struct CompiledMetricSql {
    pub sql: String,
    pub params: Vec<Value>,
    pub sql_hash: String,
    pub row_cap: u64,
}

/// Compile a governed metric into read-only parameterized SQL.
///
/// Never accepts raw SQL from callers. Operators are allowlisted.
pub fn compile_metric(desc: &MetricDescriptor, query: &MetricQuery) -> AnalyticsResult<CompiledMetricSql> {
    if query.metric != desc.id {
        return Err(AnalyticsError::Invalid(format!(
            "query metric `{}` does not match descriptor `{}`",
            query.metric, desc.id
        )));
    }
    validate_ident(&desc.source, "source")?;
    validate_ident(&desc.time_field, "time_field")?;

    let mut params: Vec<Value> = Vec::new();
    let mut where_parts = vec![
        format!("{} >= $1", desc.time_field),
        format!("{} < $2", desc.time_field),
    ];
    params.push(Value::from(query.range.from_unix));
    params.push(Value::from(query.range.to_unix));

    for (field, op, value) in &query.filters {
        validate_ident(field, "filter field")?;
        let idx = params.len() + 1;
        match op.as_str() {
            "eq" | "=" => {
                where_parts.push(format!("{field} = ${idx}"));
                params.push(Value::String(value.clone()));
            }
            "neq" | "!=" => {
                where_parts.push(format!("{field} <> ${idx}"));
                params.push(Value::String(value.clone()));
            }
            other => {
                return Err(AnalyticsError::Invalid(format!(
                    "unsupported filter operator `{other}`"
                )));
            }
        }
    }

    let select = match &desc.aggregation {
        MetricAgg::Count => "COUNT(*)::bigint".to_string(),
        MetricAgg::Sum { field } => {
            validate_ident(field, "sum field")?;
            format!("COALESCE(SUM({field}), 0)::bigint")
        }
        MetricAgg::Avg { field } => {
            validate_ident(field, "avg field")?;
            format!("COALESCE(AVG({field}), 0)::float8")
        }
    };

    let mut group_by = String::new();
    let mut select_dims = String::new();
    if !query.dimensions.is_empty() {
        for d in &query.dimensions {
            validate_ident(d, "dimension")?;
            if !desc.dimensions.iter().any(|x| x.key == *d) {
                return Err(AnalyticsError::Invalid(format!(
                    "dimension `{d}` not declared on metric"
                )));
            }
        }
        select_dims = format!("{}, ", query.dimensions.join(", "));
        group_by = format!(" GROUP BY {}", query.dimensions.join(", "));
    }

    let sql = format!(
        "SELECT {select_dims}{select} AS value FROM {} WHERE {}{group_by} LIMIT {}",
        desc.source,
        where_parts.join(" AND "),
        MAX_ROWS
    );
    let sql_hash = hash_sql(&sql, &params);
    Ok(CompiledMetricSql {
        sql,
        params,
        sql_hash,
        row_cap: MAX_ROWS,
    })
}

fn validate_ident(name: &str, label: &str) -> AnalyticsResult<()> {
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err(AnalyticsError::Invalid(format!(
            "invalid {label} identifier `{name}`"
        )));
    }
    Ok(())
}

fn hash_sql(sql: &str, params: &[Value]) -> String {
    let mut hasher = DefaultHasher::new();
    sql.hash(&mut hasher);
    for p in params {
        p.to_string().hash(&mut hasher);
    }
    format!("{:016x}", hasher.finish())
}
