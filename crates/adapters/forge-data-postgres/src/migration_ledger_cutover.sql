-- One-time ledger cutover: forge_migrations + forge_plugin_migrations
-- → forge_schema_migrations (+ attempts table). Idempotent when new tables
-- already hold rows and legacy tables are gone.
--
-- Owner mapping for historical plugin_id values is applied by the Rust runner
-- (MigrationOwner::from_legacy_plugin_id) before INSERT.

CREATE TABLE IF NOT EXISTS forge_schema_migrations (
    owner_kind TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    version BIGINT NOT NULL,
    name TEXT NOT NULL,
    checksum BYTEA,
    host_version TEXT,
    applied_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    duration_ms BIGINT,
    PRIMARY KEY (owner_kind, owner_id, version)
);

CREATE TABLE IF NOT EXISTS forge_schema_migration_attempts (
    id BIGSERIAL PRIMARY KEY,
    owner_kind TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    version BIGINT NOT NULL,
    host_version TEXT,
    started_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    finished_at TIMESTAMPTZ,
    outcome TEXT NOT NULL,
    error_summary TEXT
);
