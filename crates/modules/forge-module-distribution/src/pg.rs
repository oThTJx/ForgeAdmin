//! Postgres DDL + accrue persistence for `distribution_accrual`.

use forge_data::{Executor, Statement, Value as DataValue};
use forge_module_distribution_api::AccrualId;
use std::sync::Arc;

/// CREATE TABLE for namespaced migration fragment.
pub const DISTRIBUTION_ACCRUAL_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS distribution_accrual (
    id TEXT PRIMARY KEY,
    idempotency_key TEXT NOT NULL UNIQUE,
    order_id TEXT NOT NULL,
    total_cents BIGINT NOT NULL,
    commission_bps INTEGER NOT NULL,
    buyer_id TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
"#;

/// Columns exposed through Admin `TableResourceProvider`.
pub const DISTRIBUTION_ACCRUAL_COLUMNS: &[&str] = &[
    "id",
    "idempotency_key",
    "order_id",
    "total_cents",
    "commission_bps",
    "buyer_id",
    "created_at",
];

/// Persist an accrual row (idempotent on `idempotency_key`).
pub async fn upsert_accrual(
    db: &Arc<dyn Executor>,
    id: &AccrualId,
    idempotency_key: &str,
    order_id: &str,
    total_cents: i64,
    commission_bps: u32,
    buyer_id: Option<&str>,
) -> Result<(), String> {
    db.execute(Statement::new(
        r#"
        INSERT INTO distribution_accrual
          (id, idempotency_key, order_id, total_cents, commission_bps, buyer_id)
        VALUES ($1, $2, $3, $4, $5, $6)
        ON CONFLICT (idempotency_key) DO NOTHING
        "#,
        vec![
            DataValue::String(id.as_str().to_string()),
            DataValue::String(idempotency_key.to_string()),
            DataValue::String(order_id.to_string()),
            DataValue::I64(total_cents),
            DataValue::I64(commission_bps as i64),
            match buyer_id {
                Some(v) if !v.is_empty() => DataValue::String(v.to_string()),
                _ => DataValue::Null,
            },
        ],
    ))
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Load accrual id for an existing idempotency key (conflict path).
pub async fn find_accrual_id_by_key(
    db: &Arc<dyn Executor>,
    idempotency_key: &str,
) -> Result<Option<String>, String> {
    let rows = db
        .fetch_all(Statement::new(
            "SELECT id FROM distribution_accrual WHERE idempotency_key = $1 LIMIT 1",
            vec![DataValue::String(idempotency_key.to_string())],
        ))
        .await
        .map_err(|e| e.to_string())?;
    Ok(rows.first().and_then(|row| match row.get("id") {
        Some(DataValue::String(id)) => Some(id.clone()),
        _ => None,
    }))
}
