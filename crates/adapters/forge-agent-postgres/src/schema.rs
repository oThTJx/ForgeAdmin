//! Idempotent SQL for Agent run state and tool execution claims.

pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_agent_runs (
    run_id TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL,
    version BIGINT NOT NULL DEFAULT 1,
    status TEXT NOT NULL,
    envelope JSONB NOT NULL,
    tenant_id TEXT,
    scope_key TEXT NOT NULL DEFAULT 'single-tenant',
    actor_user_id TEXT NOT NULL DEFAULT '',
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS forge_agent_tool_claims (
    run_id TEXT NOT NULL REFERENCES forge_agent_runs(run_id) ON DELETE CASCADE,
    tool_call_id TEXT NOT NULL,
    tool_name TEXT NOT NULL,
    arguments_hash TEXT NOT NULL,
    status TEXT NOT NULL,
    attempt INT NOT NULL DEFAULT 0,
    result_or_error JSONB,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (run_id, tool_call_id)
);

CREATE INDEX IF NOT EXISTS forge_agent_runs_conversation_idx
    ON forge_agent_runs (conversation_id);

CREATE INDEX IF NOT EXISTS forge_agent_runs_scope_actor_idx
    ON forge_agent_runs (scope_key, actor_user_id, updated_at);
"#;
