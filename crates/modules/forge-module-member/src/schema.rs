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
