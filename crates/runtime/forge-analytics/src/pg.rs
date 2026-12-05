//! Postgres metric executor stub (parameterized SQL from the compiler).

use forge_contracts::analytics::{AnalyticsError, AnalyticsResult, MetricResult};
use serde_json::Value;

use crate::compile::CompiledMetricSql;

/// Executes compiled metric SQL. Production hosts inject a real DB executor;
/// this type documents the boundary (read-only, row cap, hash).
pub struct PgMetricExecutor;

impl PgMetricExecutor {
    pub fn execute_compiled(
        &self,
        compiled: &CompiledMetricSql,
        rows: &[(Value,)],
    ) -> AnalyticsResult<MetricResult> {
        if rows.len() as u64 > compiled.row_cap {
            return Err(AnalyticsError::Internal(format!(
                "row cap {} exceeded",
                compiled.row_cap
            )));
        }
        let value = rows
            .first()
            .and_then(|r| r.0.get("value").cloned())
            .unwrap_or(Value::from(0));
        Ok(MetricResult {
            metric: String::new(),
            value,
            row_count: rows.len() as u64,
            sql_hash: compiled.sql_hash.clone(),
        })
    }
}
