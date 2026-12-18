//! Enterprise auth persistence: TOTP MFA, WebAuthn credentials, API keys, MFA pending tickets.

mod api_keys;
mod mfa_pending;
mod totp_store;
mod webauthn_store;

pub use api_keys::{ApiKeyStore, MemoryApiKeyStore, SharedApiKeys};
pub use mfa_pending::{
    MemoryMfaPendingStore, MfaPendingStore, MfaPendingTicket, SharedMfaPending,
    MFA_PENDING_TTL_SECS,
};
pub use totp_store::{MemoryTotpStore, SharedTotpStore, TotpStore};
pub use webauthn_store::{MemoryWebAuthnCredStore, SharedWebAuthnCreds, WebAuthnCredStore};

#[cfg(feature = "postgres")]
pub use api_keys::PgApiKeyStore;
#[cfg(feature = "postgres")]
pub use mfa_pending::PgMfaPendingStore;
#[cfg(feature = "postgres")]
pub use totp_store::PgTotpStore;
#[cfg(feature = "postgres")]
pub use webauthn_store::PgWebAuthnCredStore;

use forge_admin_runtime::MigrationFragment;

/// Module-local DDL for enterprise auth tables (system MigrationContribution).
pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_user_mfa (
    user_id TEXT PRIMARY KEY,
    totp_ciphertext BYTEA NOT NULL,
    last_timestep BIGINT,
    recovery_hashes JSONB NOT NULL DEFAULT '[]'::jsonb,
    enabled_at_unix BIGINT NOT NULL,
    confirmed BOOLEAN NOT NULL DEFAULT FALSE
);
CREATE TABLE IF NOT EXISTS forge_webauthn_credentials (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL,
    public_key BYTEA NOT NULL,
    sign_count BIGINT NOT NULL DEFAULT 0,
    origin TEXT NOT NULL,
    revoked BOOLEAN NOT NULL DEFAULT FALSE,
    created_at_unix BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS forge_webauthn_user_idx
    ON forge_webauthn_credentials(user_id);
CREATE TABLE IF NOT EXISTS forge_api_keys (
    id TEXT PRIMARY KEY,
    actor TEXT NOT NULL,
    prefix TEXT NOT NULL UNIQUE,
    secret_hash TEXT NOT NULL,
    scopes JSONB NOT NULL DEFAULT '[]'::jsonb,
    tenant_scope TEXT NOT NULL DEFAULT 'global',
    tenant_id TEXT,
    expires_at_unix BIGINT,
    revoked BOOLEAN NOT NULL DEFAULT FALSE,
    last_used_at_unix BIGINT,
    created_at_unix BIGINT NOT NULL,
    CONSTRAINT forge_api_keys_tenant_check CHECK (
        (tenant_scope = 'tenant' AND tenant_id IS NOT NULL AND tenant_id <> '')
        OR (tenant_scope = 'global' AND tenant_id IS NULL)
    )
);
CREATE INDEX IF NOT EXISTS forge_api_keys_actor_idx ON forge_api_keys(actor);
CREATE INDEX IF NOT EXISTS forge_api_keys_tenant_idx ON forge_api_keys(tenant_id)
    WHERE tenant_id IS NOT NULL;
CREATE TABLE IF NOT EXISTS forge_mfa_pending (
    token TEXT PRIMARY KEY,
    user_id TEXT NOT NULL,
    client_ip TEXT,
    factors JSONB NOT NULL DEFAULT '[]'::jsonb,
    expires_at_unix BIGINT NOT NULL
);
"#;

pub fn migration_fragments() -> Vec<MigrationFragment> {
    vec![
        MigrationFragment::new(
            1,
            "schema-baseline",
            include_str!("../migrations/0001_baseline.sql"),
        ),
        MigrationFragment::new(
            8,
            "orphan-memberships",
            include_str!("../migrations/0008_orphan_memberships.sql"),
        ),
        MigrationFragment::new(
            9,
            "read-model-product",
            include_str!("../migrations/0009_read_model_product.sql"),
        ),
    ]
}
