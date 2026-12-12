CREATE TABLE IF NOT EXISTS forge_schema_migrations (
    owner_kind TEXT NOT NULL CHECK (owner_kind IN ('host', 'module')),
    owner_id TEXT NOT NULL,
    version BIGINT NOT NULL CHECK (version > 0),
    name TEXT NOT NULL,
    checksum BYTEA NOT NULL CHECK (octet_length(checksum) = 32),
    applied_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    duration_ms BIGINT NOT NULL DEFAULT 0 CHECK (duration_ms >= 0),
    PRIMARY KEY (owner_kind, owner_id, version)
);

CREATE TABLE IF NOT EXISTS forge_schema_migration_attempts (
    id BIGSERIAL PRIMARY KEY,
    owner_kind TEXT NOT NULL CHECK (owner_kind IN ('host', 'module')),
    owner_id TEXT NOT NULL,
    version BIGINT NOT NULL CHECK (version > 0),
    started_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    finished_at TIMESTAMPTZ,
    outcome TEXT NOT NULL CHECK (outcome IN ('success', 'failure')),
    error_summary TEXT
);

CREATE INDEX IF NOT EXISTS forge_schema_migration_attempts_owner_idx
    ON forge_schema_migration_attempts (owner_kind, owner_id, version, started_at DESC);
