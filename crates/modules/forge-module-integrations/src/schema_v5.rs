//! Clean-cutover schema for application, merchant, and provider trust config.

use forge_admin_runtime::MigrationFragment;

pub const INTEGRATION_APPLICATIONS_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS integration_applications (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL,
    connection_id TEXT NOT NULL UNIQUE
        REFERENCES forge_integration_connections(id) ON DELETE RESTRICT,
    provider TEXT NOT NULL,
    app_type TEXT NOT NULL,
    app_id TEXT NOT NULL,
    display_name TEXT NOT NULL,
    enabled BOOLEAN NOT NULL DEFAULT FALSE,
    config_version BIGINT NOT NULL DEFAULT 1,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (provider, app_type, app_id)
);
CREATE INDEX IF NOT EXISTS integration_applications_tenant_provider_idx
    ON integration_applications (tenant_id, provider, enabled);
"#;

pub const INTEGRATION_MERCHANT_CREDENTIALS_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS integration_merchant_credentials (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL,
    connection_id TEXT NOT NULL UNIQUE
        REFERENCES forge_integration_connections(id) ON DELETE RESTRICT,
    provider TEXT NOT NULL,
    merchant_id TEXT NOT NULL,
    display_name TEXT NOT NULL,
    enabled BOOLEAN NOT NULL DEFAULT FALSE,
    config_version BIGINT NOT NULL DEFAULT 1,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (provider, merchant_id)
);
CREATE INDEX IF NOT EXISTS integration_merchant_credentials_tenant_provider_idx
    ON integration_merchant_credentials (tenant_id, provider, enabled);
"#;

pub const INTEGRATION_PROVIDER_TRUST_KEYS_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS integration_provider_trust_keys (
    id TEXT PRIMARY KEY,
    provider TEXT NOT NULL,
    scope TEXT NOT NULL,
    scope_id TEXT,
    key_id TEXT NOT NULL,
    secret_ref TEXT NOT NULL,
    valid_from TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    valid_until TIMESTAMPTZ,
    enabled BOOLEAN NOT NULL DEFAULT FALSE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (scope IN ('provider', 'application', 'merchant')),
    CHECK (scope = 'provider' OR scope_id IS NOT NULL)
);
CREATE UNIQUE INDEX IF NOT EXISTS integration_provider_trust_keys_identity_idx
    ON integration_provider_trust_keys (
        provider, scope, COALESCE(scope_id, ''), key_id
    );
CREATE INDEX IF NOT EXISTS integration_provider_trust_keys_lookup_idx
    ON integration_provider_trust_keys (provider, enabled, valid_from, valid_until);
"#;

pub const REMOVE_OBSOLETE_PAYMENT_AUTHORITY_SQL: &str = r#"
DELETE FROM forge_integration_secrets
 WHERE connection_id IN (
     SELECT id
       FROM forge_integration_connections
      WHERE provider_key IN (
          'wechat_pay',
          'alipay',
          'wechat_oa',
          'wechat_mnp',
          'wechat_open'
      )
 );

DELETE FROM forge_integration_connections
 WHERE provider_key IN (
     'wechat_pay',
     'alipay',
     'wechat_oa',
     'wechat_mnp',
     'wechat_open'
 );

DROP TABLE IF EXISTS forge_payment_webhook_events;
"#;

pub fn payment_migration_fragments() -> Vec<MigrationFragment> {
    vec![
        MigrationFragment::new(5, "integration-applications", INTEGRATION_APPLICATIONS_SQL),
        MigrationFragment::new(
            6,
            "integration-merchant-credentials",
            INTEGRATION_MERCHANT_CREDENTIALS_SQL,
        ),
        MigrationFragment::new(
            7,
            "integration-provider-trust-keys",
            INTEGRATION_PROVIDER_TRUST_KEYS_SQL,
        ),
        MigrationFragment::new(
            8,
            "remove-obsolete-payment-authority",
            REMOVE_OBSOLETE_PAYMENT_AUTHORITY_SQL,
        ),
    ]
}
