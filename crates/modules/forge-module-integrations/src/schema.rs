//! DDL for integration connections + encrypted secrets.

/// Ledger fragment v1 — do not mutate after first release.
pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_integration_connections (
    id TEXT PRIMARY KEY,
    provider_key TEXT NOT NULL UNIQUE,
    kind TEXT NOT NULL,
    enabled BOOLEAN NOT NULL DEFAULT FALSE,
    config_json JSONB NOT NULL DEFAULT '{}'::jsonb,
    status TEXT NOT NULL DEFAULT 'unknown',
    source TEXT NOT NULL DEFAULT 'db',
    last_probe_at TIMESTAMPTZ,
    last_probe_error TEXT,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_forge_integ_conn_kind
    ON forge_integration_connections (kind);

CREATE TABLE IF NOT EXISTS forge_integration_secrets (
    connection_id TEXT NOT NULL REFERENCES forge_integration_connections(id) ON DELETE CASCADE,
    field_key TEXT NOT NULL,
    ciphertext BYTEA NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (connection_id, field_key)
);

CREATE TABLE IF NOT EXISTS forge_sms_templates (
    id TEXT PRIMARY KEY,
    channel_provider TEXT NOT NULL,
    code TEXT NOT NULL,
    sign_name TEXT,
    title TEXT NOT NULL DEFAULT '',
    content TEXT NOT NULL DEFAULT '',
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (channel_provider, code)
);
"#;

/// Ledger fragment v2 — payment webhook idempotency.
pub const PAYMENT_EVENTS_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_payment_webhook_events (
    provider TEXT NOT NULL,
    event_id TEXT NOT NULL,
    summary TEXT NOT NULL DEFAULT '',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (provider, event_id)
);
"#;

/// Ledger fragment v3 — settlement fields + enqueue redrive status.
pub const PAYMENT_EVENTS_V3_SQL: &str = r#"
ALTER TABLE forge_payment_webhook_events
    ADD COLUMN IF NOT EXISTS status TEXT NOT NULL DEFAULT 'claimed';
ALTER TABLE forge_payment_webhook_events
    ADD COLUMN IF NOT EXISTS out_trade_no TEXT;
ALTER TABLE forge_payment_webhook_events
    ADD COLUMN IF NOT EXISTS amount_cents BIGINT;
ALTER TABLE forge_payment_webhook_events
    ADD COLUMN IF NOT EXISTS trade_state TEXT;
ALTER TABLE forge_payment_webhook_events
    ADD COLUMN IF NOT EXISTS enqueue_error TEXT;
CREATE INDEX IF NOT EXISTS forge_payment_webhook_events_status_idx
    ON forge_payment_webhook_events(status, created_at DESC);
"#;

/// Ledger fragment v4 — secret rotation + apply visibility.
pub const CONNECTIONS_V4_SQL: &str = r#"
ALTER TABLE forge_integration_connections
    ADD COLUMN IF NOT EXISTS last_secret_rotated_at TIMESTAMPTZ;
"#;
