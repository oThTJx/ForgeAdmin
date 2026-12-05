//! Frozen host migration 6 DDL source for `forge_notifications`.
//!
//! Inbox runtime lives in `forge-module-messaging`. Do **not** change this SQL
//! string — host ledger checksum for version 6 is immutable.

/// Exact body embedded in host migration version 6 (`notifications`).
pub const PG_NOTIFICATIONS_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_notifications (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    level TEXT NOT NULL DEFAULT 'info',
    link TEXT,
    read_at BIGINT,
    created_at BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS forge_notifications_user_idx
    ON forge_notifications(user_id, created_at DESC);
"#;
