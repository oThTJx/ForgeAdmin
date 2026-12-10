use forge_admin_runtime::MigrationFragment;

pub const VERIFICATION_POLICY_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_verification_policies (
    channel TEXT PRIMARY KEY CHECK (channel IN ('email', 'sms')),
    test_mode BOOLEAN NOT NULL DEFAULT FALSE,
    test_recipients TEXT[] NOT NULL DEFAULT '{}',
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS forge_verification_test_messages (
    id TEXT PRIMARY KEY,
    challenge_key TEXT NOT NULL UNIQUE,
    channel TEXT NOT NULL CHECK (channel IN ('email', 'sms')),
    destination_masked TEXT NOT NULL,
    code_ciphertext BYTEA NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    revealed_at TIMESTAMPTZ,
    revealed_by TEXT
);
CREATE INDEX IF NOT EXISTS idx_forge_verification_test_messages_exp
    ON forge_verification_test_messages (expires_at);
"#;

pub fn verification_migration_fragments() -> Vec<MigrationFragment> {
    vec![MigrationFragment::new(
        9,
        "integration-verification-policy",
        VERIFICATION_POLICY_SQL,
    )]
}
