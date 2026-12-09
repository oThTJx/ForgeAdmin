pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_members (
    id TEXT PRIMARY KEY,
    mobile TEXT UNIQUE,
    password_hash TEXT,
    nickname TEXT NOT NULL DEFAULT '',
    avatar TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'active',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_forge_members_mobile ON forge_members (mobile);

CREATE TABLE IF NOT EXISTS forge_member_social_binds (
    id TEXT PRIMARY KEY,
    member_id TEXT NOT NULL REFERENCES forge_members(id) ON DELETE CASCADE,
    provider TEXT NOT NULL,
    openid TEXT NOT NULL,
    unionid TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (provider, openid)
);

CREATE INDEX IF NOT EXISTS idx_forge_member_social_member
    ON forge_member_social_binds (member_id);
CREATE INDEX IF NOT EXISTS idx_forge_member_social_union
    ON forge_member_social_binds (unionid);

CREATE TABLE IF NOT EXISTS forge_member_sessions (
    token_hash TEXT PRIMARY KEY,
    member_id TEXT NOT NULL REFERENCES forge_members(id) ON DELETE CASCADE,
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_forge_member_sessions_member
    ON forge_member_sessions (member_id);
"#;

/// Ledger fragment v2 — last login visibility for admin lifecycle.
pub const MEMBERS_V2_SQL: &str = r#"
ALTER TABLE forge_members
    ADD COLUMN IF NOT EXISTS last_login_at TIMESTAMPTZ;
"#;

/// Ledger fragment v3 — durable SMS OTP codes (multi-replica safe).
pub const MEMBERS_V3_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_member_sms_codes (
    mobile TEXT PRIMARY KEY,
    code_hash TEXT NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_forge_member_sms_codes_exp
    ON forge_member_sms_codes (expires_at);
"#;

/// Ledger fragment v4 — unified member identities and verification state.
pub const MEMBERS_V4_SQL: &str = r#"
ALTER TABLE forge_members
    ADD COLUMN IF NOT EXISTS email TEXT,
    ADD COLUMN IF NOT EXISTS test_only BOOLEAN NOT NULL DEFAULT FALSE;

CREATE UNIQUE INDEX IF NOT EXISTS idx_forge_members_email_lower
    ON forge_members (lower(email))
    WHERE email IS NOT NULL;
CREATE UNIQUE INDEX IF NOT EXISTS idx_forge_members_mobile_unique
    ON forge_members (mobile)
    WHERE mobile IS NOT NULL;

CREATE TABLE IF NOT EXISTS forge_verification_challenges (
    channel TEXT NOT NULL CHECK (channel IN ('email', 'sms')),
    destination_key TEXT NOT NULL,
    code_hash TEXT NOT NULL,
    attempts SMALLINT NOT NULL DEFAULT 0,
    delivery_mode TEXT NOT NULL CHECK (delivery_mode IN ('live', 'test')),
    provider_request_id TEXT,
    last_sent_at TIMESTAMPTZ NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (channel, destination_key)
);
CREATE INDEX IF NOT EXISTS idx_forge_verification_challenges_exp
    ON forge_verification_challenges (expires_at);

CREATE TABLE IF NOT EXISTS forge_verification_rate_limits (
    scope_key TEXT PRIMARY KEY,
    window_started_at TIMESTAMPTZ NOT NULL,
    count INTEGER NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

DROP TABLE IF EXISTS forge_member_sms_codes;
"#;
