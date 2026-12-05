//! Postgres DDL for distribution_accrual (Module-owned table).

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
