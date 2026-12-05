//! Postgres projection for agent runs (feature `postgres`).
//!
//! Schema (apply via host migrations when `agent-run` is enabled):
//!
//! ```sql
//! CREATE TABLE IF NOT EXISTS agent_run (
//!   id TEXT PRIMARY KEY,
//!   kind TEXT NOT NULL,
//!   status TEXT NOT NULL,
//!   input JSONB NOT NULL,
//!   current_step INT NOT NULL DEFAULT 0,
//!   artifacts JSONB NOT NULL DEFAULT '[]',
//!   created_by JSONB NOT NULL,
//!   tenant TEXT,
//!   last_checkpoint JSONB,
//!   idempotency_key TEXT UNIQUE
//! );
//! CREATE TABLE IF NOT EXISTS agent_run_step (
//!   run_id TEXT NOT NULL REFERENCES agent_run(id),
//!   step INT NOT NULL,
//!   output JSONB NOT NULL,
//!   PRIMARY KEY (run_id, step)
//! );
//! ```
//!
//! Transitions: `UPDATE agent_run SET status = $next WHERE id = $id AND status = $expected`.

/// SQL applied by host MigrationContribution when feature `agent-run` is on.
pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS agent_run (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  status TEXT NOT NULL,
  input JSONB NOT NULL,
  current_step INT NOT NULL DEFAULT 0,
  artifacts JSONB NOT NULL DEFAULT '[]',
  created_by JSONB NOT NULL,
  tenant TEXT,
  last_checkpoint JSONB,
  idempotency_key TEXT UNIQUE
);
CREATE TABLE IF NOT EXISTS agent_run_step (
  run_id TEXT NOT NULL REFERENCES agent_run(id),
  step INT NOT NULL,
  output JSONB NOT NULL,
  PRIMARY KEY (run_id, step)
);
"#;
