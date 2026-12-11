//! Namespaced AI control-plane DDL (MigrationContribution fragments).

use forge_admin_runtime::MigrationFragment;

pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_ai_provider_connection (
    id TEXT PRIMARY KEY,
    preset_id TEXT,
    display_name TEXT NOT NULL,
    base_url TEXT NOT NULL,
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    version BIGINT NOT NULL DEFAULT 1,
    created_at_unix_ms BIGINT NOT NULL DEFAULT 0,
    updated_at_unix_ms BIGINT NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS forge_ai_provider_credential (
    id TEXT PRIMARY KEY,
    connection_id TEXT NOT NULL REFERENCES forge_ai_provider_connection(id) ON DELETE CASCADE,
    label TEXT NOT NULL,
    secret_ref JSONB NOT NULL,
    priority INT NOT NULL DEFAULT 0,
    weight INT NOT NULL DEFAULT 1,
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    limits JSONB NOT NULL DEFAULT '{}'::jsonb,
    version BIGINT NOT NULL DEFAULT 1,
    UNIQUE (connection_id, label)
);

CREATE TABLE IF NOT EXISTS forge_ai_model_deployment (
    id TEXT PRIMARY KEY,
    alias TEXT NOT NULL,
    connection_id TEXT NOT NULL REFERENCES forge_ai_provider_connection(id) ON DELETE RESTRICT,
    upstream_model TEXT NOT NULL,
    operation TEXT NOT NULL,
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    endpoint JSONB NOT NULL,
    capabilities JSONB NOT NULL DEFAULT '{}'::jsonb,
    billing JSONB NOT NULL,
    default_params JSONB NOT NULL DEFAULT '{}'::jsonb,
    conformance TEXT NOT NULL DEFAULT 'unknown',
    version BIGINT NOT NULL DEFAULT 1
);

CREATE TABLE IF NOT EXISTS forge_ai_route (
    route_key TEXT NOT NULL,
    tenant_id TEXT NOT NULL DEFAULT '',
    owner TEXT NOT NULL,
    operation TEXT NOT NULL,
    requirements JSONB NOT NULL DEFAULT '{}'::jsonb,
    params JSONB NOT NULL DEFAULT '{}'::jsonb,
    prompt_binding JSONB,
    admission_policy_id TEXT,
    budget_policy_id TEXT,
    version BIGINT NOT NULL DEFAULT 1,
    PRIMARY KEY (route_key, tenant_id)
);

CREATE TABLE IF NOT EXISTS forge_ai_route_target (
    route_key TEXT NOT NULL,
    tenant_id TEXT NOT NULL DEFAULT '',
    position INT NOT NULL,
    deployment_id TEXT NOT NULL REFERENCES forge_ai_model_deployment(id) ON DELETE RESTRICT,
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    param_overrides JSONB NOT NULL DEFAULT '{}'::jsonb,
    PRIMARY KEY (route_key, tenant_id, position)
);

CREATE TABLE IF NOT EXISTS forge_ai_prompt (
    prompt_key TEXT PRIMARY KEY,
    owner TEXT NOT NULL,
    locale TEXT,
    variables JSONB NOT NULL DEFAULT '[]'::jsonb,
    output_schema JSONB,
    active_version TEXT,
    version BIGINT NOT NULL DEFAULT 1
);

CREATE TABLE IF NOT EXISTS forge_ai_prompt_version (
    prompt_key TEXT NOT NULL REFERENCES forge_ai_prompt(prompt_key) ON DELETE CASCADE,
    version_id TEXT NOT NULL,
    status TEXT NOT NULL,
    messages JSONB NOT NULL,
    fragments JSONB NOT NULL DEFAULT '[]'::jsonb,
    content_hash TEXT NOT NULL,
    created_by TEXT NOT NULL,
    output_schema JSONB,
    published_at_unix_ms BIGINT,
    PRIMARY KEY (prompt_key, version_id)
);

CREATE TABLE IF NOT EXISTS forge_ai_rate_limit_policy (
    id TEXT PRIMARY KEY,
    version BIGINT NOT NULL DEFAULT 1,
    policy JSONB NOT NULL DEFAULT '{}'::jsonb
);

CREATE TABLE IF NOT EXISTS forge_ai_budget_policy (
    id TEXT PRIMARY KEY,
    version BIGINT NOT NULL DEFAULT 1,
    tenant_id TEXT,
    route TEXT,
    budget_micros BIGINT NOT NULL,
    alert_threshold_bps INT
);

CREATE TABLE IF NOT EXISTS forge_ai_budget_window (
    tenant_id TEXT PRIMARY KEY,
    budget_micros BIGINT NOT NULL,
    spent_micros BIGINT NOT NULL DEFAULT 0,
    reserved_micros BIGINT NOT NULL DEFAULT 0,
    updated_at_unix_ms BIGINT NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS forge_ai_budget_reservation (
    reservation_id BIGSERIAL PRIMARY KEY,
    tenant_id TEXT NOT NULL REFERENCES forge_ai_budget_window(tenant_id) ON DELETE CASCADE,
    reserved_micros BIGINT NOT NULL,
    created_at_unix_ms BIGINT NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS forge_ai_invocation (
    invocation_id TEXT PRIMARY KEY,
    request_id TEXT NOT NULL,
    route TEXT NOT NULL,
    operation TEXT NOT NULL,
    control_plane_version BIGINT NOT NULL,
    route_version BIGINT NOT NULL,
    prompt_snapshot JSONB NOT NULL DEFAULT '{}'::jsonb,
    tenant_id TEXT,
    status TEXT NOT NULL,
    error_code TEXT,
    cost_micros BIGINT NOT NULL DEFAULT 0,
    finish_reason TEXT,
    created_at_unix_ms BIGINT NOT NULL DEFAULT 0,
    finished_at_unix_ms BIGINT
);

CREATE TABLE IF NOT EXISTS forge_ai_attempt (
    invocation_id TEXT NOT NULL REFERENCES forge_ai_invocation(invocation_id) ON DELETE CASCADE,
    attempt_index INT NOT NULL,
    deployment_id TEXT NOT NULL,
    credential_id TEXT,
    admission_scope TEXT NOT NULL,
    admission_decision TEXT NOT NULL,
    rate_delayed_ms BIGINT NOT NULL DEFAULT 0,
    status TEXT NOT NULL,
    error_code TEXT,
    latency_ms BIGINT NOT NULL DEFAULT 0,
    outcome_unknown BOOLEAN NOT NULL DEFAULT FALSE,
    PRIMARY KEY (invocation_id, attempt_index)
);

CREATE TABLE IF NOT EXISTS forge_ai_media_job (
    tenant_key TEXT NOT NULL DEFAULT '',
    route TEXT NOT NULL,
    invocation_id TEXT NOT NULL,
    job_id TEXT NOT NULL,
    tenant_id TEXT,
    status TEXT NOT NULL,
    output JSONB,
    error_code TEXT,
    updated_at_unix_ms BIGINT NOT NULL DEFAULT 0,
    PRIMARY KEY (tenant_key, route, invocation_id, job_id)
);

CREATE TABLE IF NOT EXISTS forge_ai_conformance_run (
    id TEXT PRIMARY KEY,
    deployment_id TEXT NOT NULL,
    adapter_id TEXT NOT NULL,
    status TEXT NOT NULL,
    detail JSONB NOT NULL DEFAULT '{}'::jsonb,
    ran_at_unix_ms BIGINT NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS forge_ai_usage_daily (
    day DATE NOT NULL,
    tenant_key TEXT NOT NULL DEFAULT '',
    route TEXT NOT NULL,
    deployment_id TEXT NOT NULL,
    input_tokens BIGINT NOT NULL DEFAULT 0,
    output_tokens BIGINT NOT NULL DEFAULT 0,
    cost_micros BIGINT NOT NULL DEFAULT 0,
    PRIMARY KEY (day, tenant_key, route, deployment_id)
);

CREATE TABLE IF NOT EXISTS forge_ai_control_plane_meta (
    id SMALLINT PRIMARY KEY DEFAULT 1 CHECK (id = 1),
    published_version BIGINT NOT NULL DEFAULT 0,
    seed_id TEXT,
    seed_version INT
);
"#;

pub const BUDGET_POLICY_ID_MIGRATION_SQL: &str = r#"
ALTER TABLE forge_ai_route
  ADD COLUMN IF NOT EXISTS budget_policy_id TEXT;
"#;

pub fn migration_fragments() -> Vec<MigrationFragment> {
    vec![
        MigrationFragment::new(1, "ai-control-plane", SCHEMA_SQL),
        MigrationFragment::new(2, "ai-route-budget-policy", BUDGET_POLICY_ID_MIGRATION_SQL),
    ]
}

/// Assert product schema never revives the legacy single-row policy table.
pub fn schema_mentions_legacy_policy() -> bool {
    SCHEMA_SQL.contains("forge_ai_policy")
}
