//! Postgres-backed job queue with lease / visibility timeout (ADR-018).
#![cfg(feature = "postgres")]

use crate::actor::JobActor;
use crate::error::{JobError, JobResult};
use crate::queue::{
    options_from_envelope, retry_backoff_secs, Claim, ClaimedJob, DeadLetter, JobEnvelope,
    JobQueue, JobQueueFuture, JobQueueStats,
};
use crate::run::{JobRun, JobRunFuture, JobRunList, JobRunListQuery, JobRunStatus, JobRunStore};
use forge_contracts::capability::TenantScope;
use forge_contracts::jobs::{EnqueueOptions, EnqueueResult};
use forge_data_postgres::PgDatabase;
use serde_json::Value as JsonValue;
use std::time::Duration;
use uuid::Uuid;

pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_jobs (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    payload JSONB NOT NULL,
    attempt INT NOT NULL,
    enqueued_by JSONB,
    tenant_scope TEXT NOT NULL,
    tenant_id TEXT,
    tenant_product_id TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    available_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    locked_until TIMESTAMPTZ,
    locked_by TEXT,
    status TEXT NOT NULL DEFAULT 'pending',
    priority INT NOT NULL DEFAULT 0,
    unique_key TEXT,
    enqueue_id TEXT,
    deliveries INT NOT NULL DEFAULT 0,
    lease_token TEXT,
    schedule_id TEXT,
    last_error TEXT,
    last_failed_at TIMESTAMPTZ,
    trace_context JSONB,
    CONSTRAINT forge_jobs_tenant_scope_check CHECK (
        (tenant_scope = 'tenant' AND tenant_id IS NOT NULL AND tenant_id <> '')
        OR (tenant_scope = 'global' AND tenant_id IS NULL AND tenant_product_id IS NULL)
    )
);
CREATE INDEX IF NOT EXISTS forge_jobs_claim_priority_idx
    ON forge_jobs (priority DESC, available_at, created_at)
    WHERE status = 'pending';
CREATE INDEX IF NOT EXISTS forge_jobs_tenant_status_idx
    ON forge_jobs (tenant_scope, tenant_id, status);
CREATE UNIQUE INDEX IF NOT EXISTS forge_jobs_unique_pending_idx
    ON forge_jobs (unique_key)
    WHERE status IN ('pending', 'running')
      AND unique_key IS NOT NULL;

CREATE TABLE IF NOT EXISTS forge_jobs_dead (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    payload JSONB NOT NULL,
    attempt INT NOT NULL,
    enqueued_by JSONB,
    tenant_scope TEXT NOT NULL,
    tenant_id TEXT,
    tenant_product_id TEXT,
    trace_context JSONB,
    last_error TEXT NOT NULL,
    failed_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    deliveries INT NOT NULL DEFAULT 0,
    enqueued_at TIMESTAMPTZ,
    CONSTRAINT forge_jobs_dead_tenant_scope_check CHECK (
        (tenant_scope = 'tenant' AND tenant_id IS NOT NULL AND tenant_id <> '')
        OR (tenant_scope = 'global' AND tenant_id IS NULL AND tenant_product_id IS NULL)
    )
);
CREATE INDEX IF NOT EXISTS forge_jobs_dead_tenant_idx
    ON forge_jobs_dead (tenant_scope, tenant_id, failed_at DESC);
"#;

pub const RUNS_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_job_runs (
    id TEXT PRIMARY KEY,
    job_id TEXT NOT NULL,
    tenant_id TEXT,
    name TEXT NOT NULL,
    attempt INT NOT NULL DEFAULT 0,
    delivery INT NOT NULL DEFAULT 1,
    worker_id TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL,
    scheduled_for TIMESTAMPTZ,
    started_at TIMESTAMPTZ NOT NULL,
    finished_at TIMESTAMPTZ,
    duration_ms BIGINT,
    error TEXT,
    trace_id TEXT,
    schedule_id TEXT
);
CREATE INDEX IF NOT EXISTS forge_job_runs_job_id_idx ON forge_job_runs (job_id);
CREATE INDEX IF NOT EXISTS forge_job_runs_status_started_idx
  ON forge_job_runs (status, started_at DESC);
CREATE INDEX IF NOT EXISTS forge_job_runs_tenant_started_idx
  ON forge_job_runs (tenant_id, started_at DESC);
CREATE INDEX IF NOT EXISTS forge_job_runs_finished_idx
  ON forge_job_runs (finished_at)
  WHERE finished_at IS NOT NULL;
"#;

const LEASE_SECS: i64 = 300;

fn map_sqlx(err: sqlx::Error) -> JobError {
    JobError::Message(err.to_string())
}

/// Split a tenant scope into the persisted `(tenant_scope, tenant_id)` pair.
/// `tenant_id` is real for `Tenant` and `NULL` for explicit non-tenant scopes
/// (ADR-031: no empty-string global sentinel).
fn tenant_columns(tenant: &TenantScope) -> (&'static str, Option<String>) {
    match tenant {
        TenantScope::Tenant(id) => ("tenant", Some(id.as_str().to_string())),
        TenantScope::Global => ("global", None),
    }
}

/// Rebuild a scope from persisted columns (the table CHECK guarantees the pair).
fn tenant_from_columns(scope: &str, tenant_id: Option<String>) -> JobResult<TenantScope> {
    match scope {
        "tenant" => {
            let raw = tenant_id
                .ok_or_else(|| JobError::Message("job row has tenant scope without id".into()))?;
            TenantScope::from_raw(Some(raw.as_str())).map_err(JobError::Message)
        }
        "global" => Ok(TenantScope::Global),
        other => Err(JobError::Message(format!(
            "unknown job tenant scope: {other}"
        ))),
    }
}

#[derive(Clone)]
pub struct PgJobQueue {
    db: PgDatabase,
    worker_id: String,
    lease_secs: i64,
}

impl PgJobQueue {
    pub fn new(db: PgDatabase) -> Self {
        Self {
            db,
            worker_id: format!("w-{}", Uuid::new_v4()),
            lease_secs: LEASE_SECS,
        }
    }

    /// Override the visibility timeout (mainly for tests / long handlers).
    pub fn with_lease_secs(mut self, secs: u64) -> Self {
        self.lease_secs = secs.max(1) as i64;
        self
    }

    pub async fn ensure_schema(&self) -> JobResult<()> {
        sqlx::raw_sql(sqlx::AssertSqlSafe(SCHEMA_SQL))
            .execute(self.db.pool())
            .await
            .map_err(map_sqlx)?;
        Ok(())
    }
}

impl JobQueue for PgJobQueue {
    fn enqueue(&self, envelope: JobEnvelope) -> JobQueueFuture<'_, ()> {
        Box::pin(async move {
            let options = options_from_envelope(&envelope);
            self.enqueue_with(envelope, options).await.map(|_| ())
        })
    }

    fn enqueue_with(
        &self,
        envelope: JobEnvelope,
        options: EnqueueOptions,
    ) -> JobQueueFuture<'_, EnqueueResult> {
        Box::pin(async move {
            let mut envelope = envelope.apply_options(&options);
            envelope.deliveries = 0;
            let actor = envelope
                .enqueued_by
                .as_ref()
                .and_then(|a| serde_json::to_value(a).ok());
            let trace = envelope
                .trace_context
                .as_ref()
                .and_then(|t| serde_json::to_value(t).ok());
            let available_at_ms = options.available_at_ms;
            let (tenant_scope, tenant_id) = tenant_columns(&envelope.tenant);
            let mut tx = self.db.pool().begin().await.map_err(map_sqlx)?;

            // Serialize same-key enqueues so the active-key check cannot race
            // between the existence check and the insert.
            if let Some(key) = envelope.unique_key.as_deref() {
                sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
                    .bind(key)
                    .execute(&mut *tx)
                    .await
                    .map_err(map_sqlx)?;
                let existing = sqlx::query_as::<_, (String,)>(
                    "SELECT id FROM forge_jobs
                     WHERE unique_key = $1 AND status IN ('pending', 'running')
                     ORDER BY created_at ASC
                     LIMIT 1",
                )
                .bind(key)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_sqlx)?;
                if let Some((job_id,)) = existing {
                    tx.commit().await.map_err(map_sqlx)?;
                    return Ok(EnqueueResult::AlreadyPending { job_id });
                }
            }

            // A re-enqueue of an existing active id must not steal its claim or
            // reset its delivery count.
            let active_id = sqlx::query_as::<_, (String,)>(
                "SELECT id FROM forge_jobs WHERE id = $1 FOR UPDATE",
            )
            .bind(&envelope.id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_sqlx)?;
            if let Some((job_id,)) = active_id {
                tx.commit().await.map_err(map_sqlx)?;
                return Ok(EnqueueResult::AlreadyPending { job_id });
            }

            sqlx::query(
                "INSERT INTO forge_jobs
                    (id, name, payload, attempt, enqueued_by, available_at, status,
                     priority, unique_key, enqueue_id, trace_context, deliveries, schedule_id,
                     tenant_scope, tenant_id, tenant_product_id)
                 VALUES (
                    $1, $2, $3, $4, $5,
                    COALESCE(
                        to_timestamp(($6::float8) / 1000.0),
                        NOW()
                    ),
                    'pending', $7, $8, $9, $10, 0, $11, $12, $13, $14
                 )
                 ON CONFLICT (id) DO NOTHING",
            )
            .bind(&envelope.id)
            .bind(&envelope.name)
            .bind(&envelope.payload)
            .bind(envelope.attempt as i32)
            .bind(actor)
            .bind(available_at_ms.map(|ms| ms as f64))
            .bind(envelope.priority)
            .bind(&envelope.unique_key)
            .bind(&envelope.enqueue_id)
            .bind(trace)
            .bind(&envelope.schedule_id)
            .bind(tenant_scope)
            .bind(tenant_id)
            .bind(&envelope.tenant_product_id)
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx)?;
            tx.commit().await.map_err(map_sqlx)?;
            Ok(EnqueueResult::Enqueued {
                job_id: envelope.id.clone(),
            })
        })
    }

    fn dequeue(&self) -> JobQueueFuture<'_, Option<ClaimedJob>> {
        Box::pin(async move {
            let mut tx = self.db.pool().begin().await.map_err(map_sqlx)?;
            let lease_token = Uuid::new_v4().to_string();
            // Claim available pending jobs and expired running jobs.
            let row = sqlx::query_as::<
                _,
                (
                    String,
                    String,
                    JsonValue,
                    i32,
                    Option<JsonValue>,
                    i32,
                    Option<String>,
                    Option<String>,
                    Option<JsonValue>,
                    i32,
                    Option<String>,
                    String,
                    Option<String>,
                    Option<String>,
                ),
            >(
                "WITH candidate AS (
                    SELECT id FROM forge_jobs
                    WHERE (status = 'pending'
                           AND available_at <= NOW()
                           AND (locked_until IS NULL OR locked_until < NOW()))
                       OR (status = 'running' AND locked_until < NOW())
                    ORDER BY priority DESC, available_at ASC, created_at ASC
                    FOR UPDATE SKIP LOCKED
                    LIMIT 1
                 )
                 UPDATE forge_jobs j
                 SET status = 'running',
                     locked_until = NOW() + ($1::text || ' seconds')::interval,
                     locked_by = $2,
                     lease_token = $3,
                     deliveries = j.deliveries + 1
                 FROM candidate c
                 WHERE j.id = c.id
                 RETURNING j.id, j.name, j.payload, j.attempt, j.enqueued_by,
                           j.priority, j.unique_key, j.enqueue_id, j.trace_context,
                           j.deliveries, j.schedule_id, j.tenant_scope, j.tenant_id,
                           j.tenant_product_id",
            )
            .bind(self.lease_secs.to_string())
            .bind(&self.worker_id)
            .bind(&lease_token)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_sqlx)?;

            tx.commit().await.map_err(map_sqlx)?;

            let Some((
                id,
                name,
                payload,
                attempt,
                enqueued_by,
                priority,
                unique_key,
                enqueue_id,
                trace_context,
                deliveries,
                schedule_id,
                tenant_scope,
                tenant_id,
                tenant_product_id,
            )) = row
            else {
                return Ok(None);
            };

            let enqueued_by = enqueued_by.and_then(|v| serde_json::from_value::<JobActor>(v).ok());
            let trace_context = trace_context.and_then(|v| serde_json::from_value(v).ok());
            let tenant = tenant_from_columns(&tenant_scope, tenant_id)?;

            Ok(Some(ClaimedJob {
                envelope: JobEnvelope {
                    id: id.clone(),
                    tenant,
                    tenant_product_id,
                    name,
                    payload,
                    attempt: attempt as u32,
                    deliveries: deliveries as u32,
                    schedule_id,
                    enqueued_by,
                    priority,
                    unique_key,
                    enqueue_id,
                    trace_context,
                },
                claim: Claim {
                    job_id: id,
                    lease_token,
                },
                deliveries: deliveries as u32,
            }))
        })
    }

    fn len(&self) -> JobQueueFuture<'_, usize> {
        Box::pin(async move {
            let (count,): (i64,) = sqlx::query_as(
                "SELECT COUNT(*) FROM forge_jobs WHERE status IN ('pending', 'running')",
            )
            .fetch_one(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            Ok(count as usize)
        })
    }

    fn lease_duration(&self) -> Duration {
        Duration::from_secs(self.lease_secs as u64)
    }

    fn renew<'a>(&'a self, claim: &'a Claim) -> JobQueueFuture<'a, ()> {
        Box::pin(async move {
            let result = sqlx::query(
                "UPDATE forge_jobs
                 SET locked_until = NOW() + ($2::text || ' seconds')::interval
                 WHERE id = $1 AND lease_token = $3 AND status = 'running'
                   AND locked_until > NOW()",
            )
            .bind(&claim.job_id)
            .bind(self.lease_secs.to_string())
            .bind(&claim.lease_token)
            .execute(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            if result.rows_affected() == 0 {
                return Err(JobError::LeaseLost);
            }
            Ok(())
        })
    }

    fn complete<'a>(&'a self, claim: &'a Claim) -> JobQueueFuture<'a, ()> {
        Box::pin(async move {
            let result = sqlx::query(
                "DELETE FROM forge_jobs
                 WHERE id = $1 AND lease_token = $2 AND status = 'running'",
            )
            .bind(&claim.job_id)
            .bind(&claim.lease_token)
            .execute(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            if result.rows_affected() == 0 {
                return Err(JobError::LeaseLost);
            }
            Ok(())
        })
    }

    fn abandon<'a>(&'a self, claim: Claim, retry: bool, error: &'a str) -> JobQueueFuture<'a, ()> {
        Box::pin(async move {
            let mut tx = self.db.pool().begin().await.map_err(map_sqlx)?;
            if retry {
                let row = sqlx::query_as::<_, (i32,)>(
                    "SELECT attempt FROM forge_jobs
                     WHERE id = $1 AND lease_token = $2 AND status = 'running'
                     FOR UPDATE",
                )
                .bind(&claim.job_id)
                .bind(&claim.lease_token)
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_sqlx)?;
                let Some((attempt,)) = row else {
                    let _ = tx.rollback().await;
                    return Err(JobError::LeaseLost);
                };
                let next_attempt = attempt.saturating_add(1);
                let delay = retry_backoff_secs(next_attempt as u32) as i64;
                let result = sqlx::query(
                    "UPDATE forge_jobs SET
                        attempt = attempt + 1,
                        available_at = NOW() + ($2::text || ' seconds')::interval,
                        locked_until = NULL,
                        locked_by = NULL,
                        lease_token = NULL,
                        status = 'pending',
                        last_error = $3,
                        last_failed_at = NOW()
                     WHERE id = $1 AND lease_token = $4 AND status = 'running'",
                )
                .bind(&claim.job_id)
                .bind(delay.to_string())
                .bind(error)
                .bind(&claim.lease_token)
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx)?;
                if result.rows_affected() == 0 {
                    let _ = tx.rollback().await;
                    return Err(JobError::LeaseLost);
                }
                tx.commit().await.map_err(map_sqlx)?;
                return Ok(());
            }

            let deleted = sqlx::query_as::<
                _,
                (
                    String,
                    String,
                    JsonValue,
                    i32,
                    Option<JsonValue>,
                    Option<JsonValue>,
                    i32,
                    String,
                    Option<String>,
                    Option<String>,
                ),
            >(
                "DELETE FROM forge_jobs
                 WHERE id = $1 AND lease_token = $2 AND status = 'running'
                 RETURNING id, name, payload, attempt, enqueued_by, trace_context, deliveries,
                           tenant_scope, tenant_id, tenant_product_id",
            )
            .bind(&claim.job_id)
            .bind(&claim.lease_token)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_sqlx)?;
            let Some((
                id,
                name,
                payload,
                attempt,
                enqueued_by,
                trace_context,
                deliveries,
                tenant_scope,
                tenant_id,
                tenant_product_id,
            )) = deleted
            else {
                let _ = tx.rollback().await;
                return Err(JobError::LeaseLost);
            };
            sqlx::query(
                "INSERT INTO forge_jobs_dead
                    (id, name, payload, attempt, enqueued_by, trace_context, last_error,
                     deliveries, enqueued_at, tenant_scope, tenant_id, tenant_product_id)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, NOW(), $9, $10, $11)
                 ON CONFLICT (id) DO UPDATE SET
                    last_error = EXCLUDED.last_error,
                    attempt = EXCLUDED.attempt,
                    trace_context = EXCLUDED.trace_context,
                    deliveries = EXCLUDED.deliveries,
                    tenant_scope = EXCLUDED.tenant_scope,
                    tenant_id = EXCLUDED.tenant_id,
                    tenant_product_id = EXCLUDED.tenant_product_id,
                    failed_at = NOW()",
            )
            .bind(&id)
            .bind(&name)
            .bind(&payload)
            .bind(attempt)
            .bind(enqueued_by)
            .bind(trace_context)
            .bind(error)
            .bind(deliveries)
            .bind(tenant_scope)
            .bind(tenant_id)
            .bind(tenant_product_id)
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx)?;
            tx.commit().await.map_err(map_sqlx)?;
            Ok(())
        })
    }

    fn dead_letters(&self) -> JobQueueFuture<'_, Vec<DeadLetter>> {
        Box::pin(async move {
            let rows = sqlx::query_as::<
                _,
                (
                    String,
                    String,
                    JsonValue,
                    i32,
                    Option<JsonValue>,
                    Option<JsonValue>,
                    String,
                    i32,
                    String,
                    Option<String>,
                    Option<String>,
                ),
            >(
                "SELECT id, name, payload, attempt, enqueued_by, trace_context, last_error,
                        deliveries, tenant_scope, tenant_id, tenant_product_id
                 FROM forge_jobs_dead ORDER BY failed_at DESC LIMIT 200",
            )
            .fetch_all(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            let mut letters = Vec::with_capacity(rows.len());
            for (
                id,
                name,
                payload,
                attempt,
                enqueued_by,
                trace_context,
                last_error,
                deliveries,
                tenant_scope,
                tenant_id,
                tenant_product_id,
            ) in rows
            {
                letters.push(DeadLetter {
                    envelope: JobEnvelope {
                        id,
                        tenant: tenant_from_columns(&tenant_scope, tenant_id)?,
                        tenant_product_id,
                        name,
                        payload,
                        attempt: attempt as u32,
                        deliveries: deliveries as u32,
                        schedule_id: None,
                        enqueued_by: enqueued_by
                            .and_then(|v| serde_json::from_value::<JobActor>(v).ok()),
                        priority: 0,
                        unique_key: None,
                        enqueue_id: None,
                        trace_context: trace_context.and_then(|v| serde_json::from_value(v).ok()),
                    },
                    error: last_error,
                });
            }
            Ok(letters)
        })
    }

    fn discard_dead_letter<'a>(&'a self, id: &'a str) -> JobQueueFuture<'a, ()> {
        Box::pin(async move {
            let res = sqlx::query("DELETE FROM forge_jobs_dead WHERE id = $1")
                .bind(id)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
            if res.rows_affected() == 0 {
                return Err(JobError::Message(format!("dead letter not found: {id}")));
            }
            Ok(())
        })
    }

    fn stats(&self) -> JobQueueFuture<'_, JobQueueStats> {
        Box::pin(async move {
            let (pending,): (i64,) = sqlx::query_as(
                "SELECT COUNT(*) FROM forge_jobs
                 WHERE status = 'pending'
                   AND (locked_until IS NULL OR locked_until <= NOW())
                   AND available_at <= NOW()",
            )
            .fetch_one(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            let (running,): (i64,) = sqlx::query_as(
                "SELECT COUNT(*) FROM forge_jobs
                 WHERE status = 'running' AND locked_until > NOW()",
            )
            .fetch_one(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            let (retrying,): (i64,) = sqlx::query_as(
                "SELECT COUNT(*) FROM forge_jobs
                 WHERE status = 'pending'
                   AND available_at > NOW()",
            )
            .fetch_one(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            let (failed,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM forge_jobs_dead")
                .fetch_one(self.db.pool())
                .await
                .map_err(map_sqlx)?;
            Ok(JobQueueStats {
                pending: pending as u64,
                running: running as u64,
                retrying: retrying as u64,
                failed: failed as u64,
            })
        })
    }

    fn oldest_pending_age_secs(&self) -> JobQueueFuture<'_, f64> {
        Box::pin(async move {
            let age: Option<(Option<f64>,)> = sqlx::query_as(
                "SELECT EXTRACT(EPOCH FROM (NOW() - MIN(available_at)))
                 FROM forge_jobs
                 WHERE status = 'pending'
                   AND (locked_until IS NULL OR locked_until <= NOW())
                   AND available_at <= NOW()",
            )
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            Ok(age.and_then(|(v,)| v).unwrap_or(0.0).max(0.0))
        })
    }

    fn purge_dead_letters(&self, older_than_secs: u64) -> JobQueueFuture<'_, u64> {
        Box::pin(async move {
            let res = sqlx::query(
                "DELETE FROM forge_jobs_dead
                 WHERE failed_at < NOW() - ($1::text || ' seconds')::interval",
            )
            .bind(older_than_secs.to_string())
            .execute(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            Ok(res.rows_affected())
        })
    }

    fn requeue_dead_letter<'a>(&'a self, id: &'a str) -> JobQueueFuture<'a, JobEnvelope> {
        Box::pin(async move {
            let mut tx = self.db.pool().begin().await.map_err(map_sqlx)?;
            let row = sqlx::query_as::<
                _,
                (
                    String,
                    String,
                    JsonValue,
                    i32,
                    Option<JsonValue>,
                    Option<JsonValue>,
                    String,
                    Option<String>,
                    Option<String>,
                ),
            >(
                "SELECT id, name, payload, attempt, enqueued_by, trace_context,
                        tenant_scope, tenant_id, tenant_product_id
                 FROM forge_jobs_dead WHERE id = $1 FOR UPDATE",
            )
            .bind(id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_sqlx)?;
            let Some((
                jid,
                name,
                payload,
                _attempt,
                enqueued_by,
                trace_context,
                tenant_scope,
                tenant_id,
                tenant_product_id,
            )) = row
            else {
                let _ = tx.rollback().await;
                return Err(JobError::Message(format!("dead letter not found: {id}")));
            };
            sqlx::query("DELETE FROM forge_jobs_dead WHERE id = $1")
                .bind(&jid)
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx)?;
            let envelope = JobEnvelope {
                id: jid,
                tenant: tenant_from_columns(&tenant_scope, tenant_id)?,
                tenant_product_id,
                name,
                payload,
                attempt: 0,
                deliveries: 0,
                schedule_id: None,
                enqueued_by: enqueued_by.and_then(|v| serde_json::from_value::<JobActor>(v).ok()),
                priority: 0,
                unique_key: None,
                enqueue_id: None,
                trace_context: trace_context.and_then(|v| serde_json::from_value(v).ok()),
            };
            // Persist pending job inside the same transaction as the dead-letter delete.
            let actor = envelope
                .enqueued_by
                .as_ref()
                .and_then(|a| serde_json::to_value(a).ok());
            let trace = envelope
                .trace_context
                .as_ref()
                .and_then(|t| serde_json::to_value(t).ok());
            let (tenant_scope, tenant_id) = tenant_columns(&envelope.tenant);
            sqlx::query(
                "INSERT INTO forge_jobs
                    (id, name, payload, attempt, enqueued_by, available_at, status, trace_context,
                     deliveries, schedule_id, tenant_scope, tenant_id)
                 VALUES ($1, $2, $3, $4, $5, NOW(), 'pending', $6, 0, NULL, $7, $8)
                 ON CONFLICT (id) DO UPDATE SET
                    name = EXCLUDED.name,
                    payload = EXCLUDED.payload,
                    attempt = EXCLUDED.attempt,
                    enqueued_by = EXCLUDED.enqueued_by,
                    trace_context = EXCLUDED.trace_context,
                    tenant_scope = EXCLUDED.tenant_scope,
                    tenant_id = EXCLUDED.tenant_id,
                    available_at = NOW(),
                    locked_until = NULL,
                    locked_by = NULL,
                    lease_token = NULL,
                    status = 'pending',
                    deliveries = 0",
            )
            .bind(&envelope.id)
            .bind(&envelope.name)
            .bind(&envelope.payload)
            .bind(envelope.attempt as i32)
            .bind(actor)
            .bind(trace)
            .bind(tenant_scope)
            .bind(tenant_id)
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx)?;
            tx.commit().await.map_err(map_sqlx)?;
            Ok(envelope)
        })
    }
}

#[derive(Clone)]
pub struct PgJobRunStore {
    db: PgDatabase,
}

impl PgJobRunStore {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }

    pub async fn ensure_schema(&self) -> JobResult<()> {
        sqlx::raw_sql(sqlx::AssertSqlSafe(RUNS_SCHEMA_SQL))
            .execute(self.db.pool())
            .await
            .map_err(map_sqlx)?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)] // mirrors the explicit SQL column order
    fn map_row(
        id: String,
        job_id: String,
        name: String,
        attempt: i32,
        delivery: i32,
        worker_id: String,
        status: String,
        scheduled_for: Option<i64>,
        started_at: i64,
        finished_at: Option<i64>,
        duration_ms: Option<i64>,
        error: Option<String>,
        trace_id: Option<String>,
        schedule_id: Option<String>,
    ) -> JobResult<JobRun> {
        Ok(JobRun {
            id,
            job_id,
            name,
            attempt: attempt as u32,
            delivery: delivery as u32,
            worker_id,
            status: JobRunStatus::parse(&status)
                .ok_or_else(|| JobError::Message(format!("unknown job run status: {status}")))?,
            scheduled_for: scheduled_for.map(|v| v as u64),
            started_at: started_at as u64,
            finished_at: finished_at.map(|v| v as u64),
            duration_ms: duration_ms.map(|v| v as u64),
            error,
            trace_id,
            schedule_id,
        })
    }
}

impl JobRunStore for PgJobRunStore {
    fn start(&self, run: JobRun) -> JobRunFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO forge_job_runs (
                    id, job_id, tenant_id, name, attempt, delivery, worker_id, status,
                    scheduled_for, started_at, finished_at, duration_ms, error,
                    trace_id, schedule_id
                 ) VALUES (
                    $1, $2,
                    CASE
                        WHEN current_setting('app.tenant_id', true) IS NULL
                          OR current_setting('app.tenant_id', true) IN ('', '__no_tenant__')
                        THEN NULL
                        ELSE current_setting('app.tenant_id', true)
                    END,
                    $3, $4, $5, $6, $7,
                    CASE WHEN $8::BIGINT IS NULL THEN NULL ELSE to_timestamp($8) END,
                    to_timestamp($9), NULL, NULL, NULL, $10, $11
                 )
                 ON CONFLICT (id) DO UPDATE SET
                    job_id = EXCLUDED.job_id,
                    tenant_id = EXCLUDED.tenant_id,
                    name = EXCLUDED.name,
                    attempt = EXCLUDED.attempt,
                    delivery = EXCLUDED.delivery,
                    worker_id = EXCLUDED.worker_id,
                    status = EXCLUDED.status,
                    scheduled_for = EXCLUDED.scheduled_for,
                    started_at = EXCLUDED.started_at,
                    finished_at = NULL,
                    duration_ms = NULL,
                    error = NULL,
                    trace_id = EXCLUDED.trace_id,
                    schedule_id = EXCLUDED.schedule_id",
            )
            .bind(&run.id)
            .bind(&run.job_id)
            .bind(&run.name)
            .bind(run.attempt as i32)
            .bind(run.delivery as i32)
            .bind(&run.worker_id)
            .bind(run.status.as_str())
            .bind(run.scheduled_for.map(|v| v as i64))
            .bind(run.started_at as i64)
            .bind(&run.trace_id)
            .bind(&run.schedule_id)
            .execute(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            Ok(())
        })
    }

    fn finish(
        &self,
        id: &str,
        status: JobRunStatus,
        finished_at: u64,
        duration_ms: u64,
        error: Option<String>,
    ) -> JobRunFuture<'_, ()> {
        let id = id.to_string();
        Box::pin(async move {
            let result = sqlx::query(
                "UPDATE forge_job_runs
                 SET status = $2,
                     finished_at = to_timestamp($3),
                     duration_ms = $4,
                     error = $5
                 WHERE id = $1",
            )
            .bind(&id)
            .bind(status.as_str())
            .bind(finished_at as i64)
            .bind(duration_ms as i64)
            .bind(error)
            .execute(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            if result.rows_affected() == 0 {
                tracing::warn!(
                    run_id = %id,
                    status = status.as_str(),
                    "job run finish updated 0 rows (missing start?)"
                );
            }
            Ok(())
        })
    }

    fn get(&self, id: String) -> JobRunFuture<'_, Option<JobRun>> {
        Box::pin(async move {
            let row = sqlx::query_as::<
                _,
                (
                    String,
                    String,
                    String,
                    i32,
                    i32,
                    String,
                    String,
                    Option<i64>,
                    i64,
                    Option<i64>,
                    Option<i64>,
                    Option<String>,
                    Option<String>,
                    Option<String>,
                ),
            >(
                "SELECT id, job_id, name, attempt, delivery, worker_id, status,
                        EXTRACT(EPOCH FROM scheduled_for)::BIGINT,
                        EXTRACT(EPOCH FROM started_at)::BIGINT,
                        EXTRACT(EPOCH FROM finished_at)::BIGINT,
                        duration_ms, error, trace_id, schedule_id
                 FROM forge_job_runs WHERE id = $1",
            )
            .bind(&id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            row.map(
                |(
                    id,
                    job_id,
                    name,
                    attempt,
                    delivery,
                    worker_id,
                    status,
                    scheduled_for,
                    started_at,
                    finished_at,
                    duration_ms,
                    error,
                    trace_id,
                    schedule_id,
                )| {
                    Self::map_row(
                        id,
                        job_id,
                        name,
                        attempt,
                        delivery,
                        worker_id,
                        status,
                        scheduled_for,
                        started_at,
                        finished_at,
                        duration_ms,
                        error,
                        trace_id,
                        schedule_id,
                    )
                },
            )
            .transpose()
        })
    }

    fn list(&self, query: JobRunListQuery) -> JobRunFuture<'_, JobRunList> {
        Box::pin(async move {
            let query = query.clamped();
            let status = query.status.map(|s| s.as_str().to_string());
            let rows = sqlx::query_as::<
                _,
                (
                    i64,
                    String,
                    String,
                    String,
                    i32,
                    i32,
                    String,
                    String,
                    Option<i64>,
                    i64,
                    Option<i64>,
                    Option<i64>,
                    Option<String>,
                    Option<String>,
                    Option<String>,
                ),
            >(
                "SELECT COUNT(*) OVER() AS total,
                        id, job_id, name, attempt, delivery, worker_id, status,
                        EXTRACT(EPOCH FROM scheduled_for)::BIGINT,
                        EXTRACT(EPOCH FROM started_at)::BIGINT,
                        EXTRACT(EPOCH FROM finished_at)::BIGINT,
                        duration_ms, error, trace_id, schedule_id
                 FROM forge_job_runs
                 WHERE ($1::TEXT IS NULL OR status = $1)
                   AND ($2::TEXT IS NULL OR name = $2)
                   AND ($3::TEXT IS NULL OR job_id = $3)
                 ORDER BY started_at DESC, id DESC
                 LIMIT $4 OFFSET $5",
            )
            .bind(status)
            .bind(query.name)
            .bind(query.job_id)
            .bind(query.limit as i64)
            .bind(query.offset as i64)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            let total = rows.first().map(|(t, ..)| *t as u64).unwrap_or(0);
            let mut items = Vec::with_capacity(rows.len());
            for (
                _,
                id,
                job_id,
                name,
                attempt,
                delivery,
                worker_id,
                status,
                scheduled_for,
                started_at,
                finished_at,
                duration_ms,
                error,
                trace_id,
                schedule_id,
            ) in rows
            {
                items.push(Self::map_row(
                    id,
                    job_id,
                    name,
                    attempt,
                    delivery,
                    worker_id,
                    status,
                    scheduled_for,
                    started_at,
                    finished_at,
                    duration_ms,
                    error,
                    trace_id,
                    schedule_id,
                )?);
            }
            Ok(JobRunList { total, items })
        })
    }

    fn purge_finished(&self, older_than_unix: u64) -> JobRunFuture<'_, u64> {
        Box::pin(async move {
            let res = sqlx::query(
                "DELETE FROM forge_job_runs
                 WHERE finished_at IS NOT NULL
                   AND finished_at < to_timestamp($1)",
            )
            .bind(older_than_unix as i64)
            .execute(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            Ok(res.rows_affected())
        })
    }
}
