//! Postgres helpers for `mall_order`.

use forge_data::{Executor, Statement, Value as DataValue};
use std::sync::Arc;

pub const MALL_ORDER_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS mall_order (
    id TEXT PRIMARY KEY,
    buyer_id TEXT NOT NULL,
    total_cents BIGINT NOT NULL,
    accrual_id TEXT,
    status TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'cancelled')),
    deleted BOOLEAN NOT NULL DEFAULT FALSE,
    version INTEGER NOT NULL DEFAULT 1,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
ALTER TABLE mall_order ADD COLUMN IF NOT EXISTS status TEXT NOT NULL DEFAULT 'open';
ALTER TABLE mall_order ADD COLUMN IF NOT EXISTS deleted BOOLEAN NOT NULL DEFAULT FALSE;
ALTER TABLE mall_order ADD COLUMN IF NOT EXISTS version INTEGER NOT NULL DEFAULT 1;
"#;

pub const MALL_ORDER_COLUMNS: &[&str] = &[
    "id",
    "buyer_id",
    "total_cents",
    "accrual_id",
    "status",
    "deleted",
    "version",
    "created_at",
];

pub async fn upsert_order(
    db: &Arc<dyn Executor>,
    id: &str,
    buyer_id: &str,
    total_cents: i64,
    accrual_id: Option<&str>,
) -> Result<(), String> {
    db.execute(Statement::new(
        r#"
        INSERT INTO mall_order (id, buyer_id, total_cents, accrual_id, status, deleted, version)
        VALUES ($1, $2, $3, $4, 'open', FALSE, 1)
        ON CONFLICT (id) DO UPDATE
        SET buyer_id = EXCLUDED.buyer_id,
            total_cents = EXCLUDED.total_cents,
            accrual_id = COALESCE(EXCLUDED.accrual_id, mall_order.accrual_id),
            version = mall_order.version + 1
        "#,
        vec![
            DataValue::String(id.to_string()),
            DataValue::String(buyer_id.to_string()),
            DataValue::I64(total_cents),
            match accrual_id {
                Some(v) if !v.is_empty() => DataValue::String(v.to_string()),
                _ => DataValue::Null,
            },
        ],
    ))
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub async fn cancel_order(db: &Arc<dyn Executor>, id: &str) -> Result<(), String> {
    let result = db
        .execute(Statement::new(
            r#"
            UPDATE mall_order
            SET status = 'cancelled', version = version + 1
            WHERE id = $1 AND deleted = FALSE AND status = 'open'
            "#,
            vec![DataValue::String(id.to_string())],
        ))
        .await
        .map_err(|e| e.to_string())?;
    if result.rows_affected == 0 {
        return Err("order not cancellable".into());
    }
    Ok(())
}
