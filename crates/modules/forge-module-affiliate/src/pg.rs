//! Postgres DDL for affiliate settlements.

pub const AFFILIATE_SETTLEMENT_SCHEMA_SQL: &str = include_str!("schema_baseline.sql");

pub const AFFILIATE_SETTLEMENT_COLUMNS: &[&str] = &[
    "id",
    "order_id",
    "total_cents",
    "commission_bps",
    "rule_code",
    "tenant_id",
    "created_at",
];
