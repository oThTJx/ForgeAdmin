//! Postgres RunStore + schema (Plan 5).
//!
//! `PgRunStore` requires feature `postgres`. `SCHEMA_SQL` is always available.

use forge_contracts::run::RunError;

/// SQL applied on ensure / host migrate when `agent-run` is enabled.
pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS agent_run (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  status TEXT NOT NULL,
  input JSONB NOT NULL,
  current_step INT NOT NULL DEFAULT 0,
  artifacts JSONB NOT NULL DEFAULT '[]'::jsonb,
  created_by JSONB NOT NULL,
  tenant TEXT,
  last_checkpoint JSONB,
  idempotency_key TEXT UNIQUE,
  completed_at BIGINT
);
CREATE TABLE IF NOT EXISTS agent_run_step (
  run_id TEXT NOT NULL REFERENCES agent_run(id) ON DELETE CASCADE,
  step INT NOT NULL,
  output JSONB NOT NULL,
  PRIMARY KEY (run_id, step)
);
ALTER TABLE agent_run ADD COLUMN IF NOT EXISTS completed_at BIGINT;
"#;

#[cfg(feature = "postgres")]
mod store {
    use std::sync::Arc;

    use forge_contracts::run::{
        AgentRun, ArtifactRef, NewRun, RunError, RunId, RunStatus, RunStore,
    };
    use forge_data_postgres::PgDatabase;
    use forge_kernel::core::{AttrMap, Identity, TenantId};
    use serde_json::{json, Value};
    use sqlx::PgPool;
    use uuid::Uuid;

    use super::SCHEMA_SQL;

    fn block_on<T>(fut: impl std::future::Future<Output = T>) -> T {
        // RunStore is sync; host HTTP/DI are async. Prefer block_in_place so we
        // do not panic/deadlock when already on a multi-thread Tokio worker.
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => tokio::task::block_in_place(|| handle.block_on(fut)),
            Err(_) => tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("pg runstore runtime")
                .block_on(fut),
        }
    }

    fn status_str(s: RunStatus) -> &'static str {
        match s {
            RunStatus::Pending => "pending",
            RunStatus::Running => "running",
            RunStatus::WaitingReview => "waiting_review",
            RunStatus::Succeeded => "succeeded",
            RunStatus::Failed => "failed",
            RunStatus::Cancelled => "cancelled",
        }
    }

    fn parse_status(s: &str) -> Result<RunStatus, RunError> {
        match s {
            "pending" => Ok(RunStatus::Pending),
            "running" => Ok(RunStatus::Running),
            "waiting_review" => Ok(RunStatus::WaitingReview),
            "succeeded" => Ok(RunStatus::Succeeded),
            "failed" => Ok(RunStatus::Failed),
            "cancelled" => Ok(RunStatus::Cancelled),
            other => Err(RunError::Conflict(format!("unknown status {other}"))),
        }
    }

    fn identity_json(id: &Identity) -> Value {
        json!({
            "user_id": id.user_id,
            "perm_version": id.perm_version,
        })
    }

    fn identity_from_json(v: &Value) -> Identity {
        Identity {
            user_id: v
                .get("user_id")
                .and_then(|x| x.as_str())
                .map(|s| s.to_string()),
            entry: None,
            attrs: AttrMap::new(),
            perm_version: v.get("perm_version").and_then(|x| x.as_u64()).unwrap_or(0),
        }
    }

    pub struct PgRunStore {
        pool: PgPool,
    }

    impl PgRunStore {
        pub fn new(db: &PgDatabase) -> Self {
            Self {
                pool: db.pool().clone(),
            }
        }

        pub fn shared(db: &PgDatabase) -> Arc<Self> {
            Arc::new(Self::new(db))
        }

        pub async fn ensure_schema(&self) -> Result<(), RunError> {
            for stmt in SCHEMA_SQL
                .split(';')
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                sqlx::query(stmt)
                    .execute(&self.pool)
                    .await
                    .map_err(|e| RunError::Conflict(format!("schema: {e}")))?;
            }
            Ok(())
        }

        pub fn ensure_schema_blocking(&self) -> Result<(), RunError> {
            block_on(self.ensure_schema())
        }
    }

    impl RunStore for PgRunStore {
        fn create(&self, run: NewRun) -> Result<RunId, RunError> {
            block_on(async {
                if let Some(key) = &run.idempotency_key {
                    if let Some((id,)) = sqlx::query_as::<_, (String,)>(
                        "SELECT id FROM agent_run WHERE idempotency_key = $1",
                    )
                    .bind(key)
                    .fetch_optional(&self.pool)
                    .await
                    .map_err(|e| RunError::Conflict(e.to_string()))?
                    {
                        return Ok(RunId(id));
                    }
                }

                let id = Uuid::new_v4().to_string();
                let tenant = run.tenant.as_ref().map(|t| t.as_str().to_string());
                sqlx::query(
                    r#"
                    INSERT INTO agent_run
                      (id, kind, status, input, current_step, artifacts, created_by, tenant, last_checkpoint, idempotency_key)
                    VALUES ($1,$2,'pending',$3,0,'[]'::jsonb,$4,$5,NULL,$6)
                    "#,
                )
                .bind(&id)
                .bind(&run.kind)
                .bind(&run.input)
                .bind(identity_json(&run.created_by))
                .bind(tenant)
                .bind(&run.idempotency_key)
                .execute(&self.pool)
                .await
                .map_err(|e| RunError::Conflict(e.to_string()))?;
                Ok(RunId(id))
            })
        }

        fn load(&self, id: &RunId) -> Result<AgentRun, RunError> {
            block_on(async {
                let row = sqlx::query_as::<
                    _,
                    (
                        String,
                        String,
                        String,
                        Value,
                        i32,
                        Value,
                        Value,
                        Option<String>,
                        Option<Value>,
                    ),
                >(
                    r#"
                    SELECT id, kind, status, input, current_step, artifacts, created_by, tenant, last_checkpoint
                    FROM agent_run WHERE id = $1
                    "#,
                )
                .bind(&id.0)
                .fetch_optional(&self.pool)
                .await
                .map_err(|e| RunError::Conflict(e.to_string()))?
                .ok_or(RunError::NotFound)?;

                let (
                    rid,
                    kind,
                    status,
                    input,
                    step,
                    artifacts,
                    created_by,
                    tenant,
                    last_checkpoint,
                ) = row;
                let artifacts: Vec<ArtifactRef> =
                    serde_json::from_value(artifacts).unwrap_or_default();
                let tenant = match tenant {
                    Some(t) => {
                        Some(TenantId::new(t).map_err(|e| RunError::Conflict(e.to_string()))?)
                    }
                    None => None,
                };
                Ok(AgentRun {
                    id: RunId(rid),
                    kind,
                    status: parse_status(&status)?,
                    input,
                    current_step: step as u32,
                    artifacts,
                    created_by: identity_from_json(&created_by),
                    tenant,
                    last_checkpoint,
                })
            })
        }

        fn transition(
            &self,
            id: &RunId,
            expected: RunStatus,
            next: RunStatus,
        ) -> Result<(), RunError> {
            crate::state::assert_transition(expected, next)?;
            block_on(async {
                let completed = if next.is_terminal() {
                    Some(
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_secs() as i64)
                            .unwrap_or(0),
                    )
                } else {
                    None
                };
                let res = sqlx::query(
                    r#"
                    UPDATE agent_run
                    SET status = $1,
                        completed_at = COALESCE($4, completed_at)
                    WHERE id = $2 AND status = $3
                    "#,
                )
                .bind(status_str(next))
                .bind(&id.0)
                .bind(status_str(expected))
                .bind(completed)
                .execute(&self.pool)
                .await
                .map_err(|e| RunError::Conflict(e.to_string()))?;
                if res.rows_affected() == 0 {
                    let exists: Option<(String,)> =
                        sqlx::query_as("SELECT status FROM agent_run WHERE id = $1")
                            .bind(&id.0)
                            .fetch_optional(&self.pool)
                            .await
                            .map_err(|e| RunError::Conflict(e.to_string()))?;
                    return match exists {
                        None => Err(RunError::NotFound),
                        Some((have,)) => Err(RunError::Conflict(format!(
                            "expected {:?}, have {have}",
                            expected
                        ))),
                    };
                }
                Ok(())
            })
        }

        fn checkpoint(&self, id: &RunId, step: u32, output: Value) -> Result<(), RunError> {
            block_on(async {
                let res = sqlx::query(
                    "UPDATE agent_run SET current_step = $1, last_checkpoint = $2 WHERE id = $3",
                )
                .bind(step as i32)
                .bind(&output)
                .bind(&id.0)
                .execute(&self.pool)
                .await
                .map_err(|e| RunError::Conflict(e.to_string()))?;
                if res.rows_affected() == 0 {
                    return Err(RunError::NotFound);
                }
                sqlx::query(
                    r#"
                    INSERT INTO agent_run_step (run_id, step, output)
                    VALUES ($1,$2,$3)
                    ON CONFLICT (run_id, step) DO UPDATE SET output = EXCLUDED.output
                    "#,
                )
                .bind(&id.0)
                .bind(step as i32)
                .bind(&output)
                .execute(&self.pool)
                .await
                .map_err(|e| RunError::Conflict(e.to_string()))?;
                Ok(())
            })
        }

        fn add_artifact(&self, id: &RunId, artifact: ArtifactRef) -> Result<(), RunError> {
            block_on(async {
                let payload = serde_json::json!([artifact]);
                let result = sqlx::query(
                    "UPDATE agent_run SET artifacts = artifacts || $2::jsonb WHERE id = $1",
                )
                .bind(&id.0)
                .bind(payload)
                .execute(&self.pool)
                .await
                .map_err(|e| RunError::Conflict(e.to_string()))?;
                if result.rows_affected() == 0 {
                    return Err(RunError::NotFound);
                }
                Ok(())
            })
        }
    }

    impl crate::lifecycle::RunLifecycleStore for PgRunStore {
        fn list_ids(&self) -> Vec<RunId> {
            block_on(async {
                let rows: Vec<(String,)> = sqlx::query_as("SELECT id FROM agent_run")
                    .fetch_all(&self.pool)
                    .await
                    .unwrap_or_default();
                rows.into_iter().map(|(id,)| RunId(id)).collect()
            })
        }

        fn delete(&self, id: &RunId) -> Result<(), RunError> {
            block_on(async {
                let res = sqlx::query("DELETE FROM agent_run WHERE id = $1")
                    .bind(&id.0)
                    .execute(&self.pool)
                    .await
                    .map_err(|e| RunError::Conflict(e.to_string()))?;
                if res.rows_affected() == 0 {
                    return Err(RunError::NotFound);
                }
                Ok(())
            })
        }

        fn completed_at(&self, id: &RunId) -> Option<u64> {
            block_on(async {
                let row: Option<(Option<i64>,)> =
                    sqlx::query_as("SELECT completed_at FROM agent_run WHERE id = $1")
                        .bind(&id.0)
                        .fetch_optional(&self.pool)
                        .await
                        .ok()
                        .flatten();
                row.and_then(|(v,)| v.map(|n| n as u64))
            })
        }
    }
}

#[cfg(feature = "postgres")]
pub use store::PgRunStore;

/// Helper for hosts that only need the error type when postgres is off.
#[allow(dead_code)]
pub type SchemaError = RunError;
