use forge_admin_runtime::MigrationFragment;

pub const PAYMENT_BINDINGS_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS payment_bindings (
    id TEXT PRIMARY KEY,
    public_id TEXT NOT NULL,
    tenant_id TEXT NOT NULL,
    application_id TEXT NOT NULL
        REFERENCES integration_applications(id) ON DELETE RESTRICT,
    merchant_credential_id TEXT NOT NULL
        REFERENCES integration_merchant_credentials(id) ON DELETE RESTRICT,
    enabled BOOLEAN NOT NULL DEFAULT FALSE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (public_id),
    UNIQUE (application_id, merchant_credential_id)
);
CREATE INDEX IF NOT EXISTS payment_bindings_tenant_idx
    ON payment_bindings (tenant_id, enabled);
"#;

pub const PAYMENT_METHODS_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS payment_methods (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL,
    binding_id TEXT NOT NULL
        REFERENCES payment_bindings(id) ON DELETE RESTRICT,
    provider TEXT NOT NULL,
    scene TEXT NOT NULL,
    display_name TEXT NOT NULL,
    allowed_return_urls JSONB NOT NULL DEFAULT '[]'::jsonb,
    enabled BOOLEAN NOT NULL DEFAULT FALSE,
    config_version BIGINT NOT NULL DEFAULT 1,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (binding_id, scene)
);
CREATE INDEX IF NOT EXISTS payment_methods_tenant_enabled_idx
    ON payment_methods (tenant_id, enabled, provider, scene);
"#;

pub const PAYMENT_ATTEMPTS_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS payment_attempts (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL,
    method_id TEXT NOT NULL REFERENCES payment_methods(id) ON DELETE RESTRICT,
    provider TEXT NOT NULL,
    scene TEXT NOT NULL,
    binding_id TEXT NOT NULL REFERENCES payment_bindings(id) ON DELETE RESTRICT,
    application_id TEXT NOT NULL,
    merchant_credential_id TEXT NOT NULL,
    merchant_key_version_id TEXT NOT NULL,
    config_version BIGINT NOT NULL,
    source TEXT NOT NULL,
    payable_id TEXT NOT NULL,
    out_trade_no TEXT NOT NULL,
    amount_minor BIGINT NOT NULL CHECK (amount_minor > 0),
    currency TEXT NOT NULL CHECK (currency ~ '^[A-Z]{3}$'),
    status TEXT NOT NULL,
    idempotency_key TEXT NOT NULL,
    request_sha256 TEXT NOT NULL,
    provider_trade_no TEXT,
    client_action_json JSONB,
    failure_code TEXT,
    failure_message TEXT,
    expires_at TIMESTAMPTZ,
    paid_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (status IN (
        'created', 'submitting', 'pending', 'unknown', 'paid', 'failed',
        'closed', 'expired', 'refunding', 'partially_refunded', 'refunded'
    )),
    UNIQUE (tenant_id, out_trade_no),
    UNIQUE (tenant_id, source, payable_id, idempotency_key),
    UNIQUE (provider, binding_id, provider_trade_no)
);
CREATE INDEX IF NOT EXISTS payment_attempts_status_idx
    ON payment_attempts (tenant_id, status, updated_at DESC);
CREATE INDEX IF NOT EXISTS payment_attempts_payable_idx
    ON payment_attempts (tenant_id, source, payable_id, created_at DESC);
"#;

pub const PAYMENT_NOTIFICATIONS_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS payment_notifications (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL,
    binding_id TEXT NOT NULL REFERENCES payment_bindings(id) ON DELETE RESTRICT,
    attempt_id TEXT REFERENCES payment_attempts(id) ON DELETE RESTRICT,
    provider_event_id TEXT NOT NULL,
    event_type TEXT NOT NULL,
    payload_sha256 TEXT NOT NULL,
    sanitized_payload_json JSONB NOT NULL DEFAULT '{}'::jsonb,
    status TEXT NOT NULL,
    error_code TEXT,
    error_message TEXT,
    verified_at TIMESTAMPTZ,
    processed_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (status IN ('verified', 'rejected', 'applied', 'duplicate', 'orphaned')),
    UNIQUE (binding_id, provider_event_id)
);
CREATE INDEX IF NOT EXISTS payment_notifications_status_idx
    ON payment_notifications (tenant_id, status, created_at DESC);
"#;

pub const PAYMENT_REFUNDS_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS payment_refunds (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL,
    attempt_id TEXT NOT NULL REFERENCES payment_attempts(id) ON DELETE RESTRICT,
    out_refund_no TEXT NOT NULL,
    amount_minor BIGINT NOT NULL CHECK (amount_minor > 0),
    currency TEXT NOT NULL CHECK (currency ~ '^[A-Z]{3}$'),
    status TEXT NOT NULL,
    provider_refund_id TEXT,
    idempotency_key TEXT NOT NULL,
    request_sha256 TEXT NOT NULL,
    failure_code TEXT,
    failure_message TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (status IN (
        'created', 'submitting', 'pending', 'unknown', 'succeeded', 'failed', 'closed'
    )),
    UNIQUE (tenant_id, out_refund_no),
    UNIQUE (attempt_id, idempotency_key)
);
CREATE INDEX IF NOT EXISTS payment_refunds_status_idx
    ON payment_refunds (tenant_id, status, created_at DESC);
"#;

pub const PAYMENT_ACTIVE_ATTEMPTS_SQL: &str = r#"
CREATE UNIQUE INDEX IF NOT EXISTS payment_attempts_active_payable_idx
    ON payment_attempts (tenant_id, source, payable_id)
    WHERE status IN ('created', 'submitting', 'pending', 'unknown');
"#;

pub const PAYMENT_RATE_LIMITS_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS payment_rate_limits (
    scope_key TEXT PRIMARY KEY,
    window_started_at TIMESTAMPTZ NOT NULL,
    count INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS payment_rate_limits_window_idx
    ON payment_rate_limits (window_started_at);
"#;

pub fn payment_migration_fragments() -> Vec<MigrationFragment> {
    vec![
        MigrationFragment::new(1, "payment-bindings", PAYMENT_BINDINGS_SQL),
        MigrationFragment::new(2, "payment-methods", PAYMENT_METHODS_SQL),
        MigrationFragment::new(3, "payment-attempts", PAYMENT_ATTEMPTS_SQL),
        MigrationFragment::new(4, "payment-notifications", PAYMENT_NOTIFICATIONS_SQL),
        MigrationFragment::new(5, "payment-refunds", PAYMENT_REFUNDS_SQL),
        MigrationFragment::new(6, "payment-active-attempts", PAYMENT_ACTIVE_ATTEMPTS_SQL),
        MigrationFragment::new(7, "payment-rate-limits", PAYMENT_RATE_LIMITS_SQL),
    ]
}
