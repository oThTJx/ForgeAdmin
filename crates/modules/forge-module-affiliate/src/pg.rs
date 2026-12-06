//! Postgres DDL for affiliate settlements.

pub const AFFILIATE_SETTLEMENT_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS affiliate_settlement (
    id TEXT PRIMARY KEY,
    order_id TEXT NOT NULL,
    total_cents BIGINT NOT NULL,
    commission_bps INTEGER NOT NULL,
    rule_code TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
"#;

pub const AFFILIATE_SETTLEMENT_COLUMNS: &[&str] = &[
    "id",
    "order_id",
    "total_cents",
    "commission_bps",
    "rule_code",
    "created_at",
];
