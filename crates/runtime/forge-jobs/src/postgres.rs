//! Postgres-backed job queue with lease / visibility timeout (ADR-018).
#![cfg(feature = "postgres")]

use crate::actor::JobActor;
use crate::error::{JobError, JobResult};
use crate::queue::{
    options_from_envelope, retry_backoff_secs, Claim, ClaimedJob, DeadLetter, JobEnvelope,
    JobQueue, JobQueueFuture, JobQueueStats,
};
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
    last_failed_at TIMESTAMPTZ
);
ALTER TABLE forge_jobs ADD COLUMN IF NOT EXISTS enqueued_by JSONB;
ALTER TABLE forge_jobs ADD COLUMN IF NOT EXISTS available_at TIMESTAMPTZ NOT NULL DEFAULT NOW();
ALTER TABLE forge_jobs ADD COLUMN IF NOT EXISTS locked_until TIMESTAMPTZ;
ALTER TABLE forge_jobs ADD COLUMN IF NOT EXISTS locked_by TEXT;
ALTER TABLE forge_jobs ADD COLUMN IF NOT EXISTS status TEXT NOT NULL DEFAULT 'pending';
ALTER TABLE forge_jobs ADD COLUMN IF NOT EXISTS priority INT NOT NULL DEFAULT 0;
ALTER TABLE forge_jobs ADD COLUMN IF NOT EXISTS unique_key TEXT;
ALTER TABLE forge_jobs ADD COLUMN IF NOT EXISTS enqueue_id TEXT;
ALTER TABLE forge_jobs ADD COLUMN IF NOT EXISTS trace_context JSONB;
ALTER TABLE forge_jobs ADD COLUMN IF NOT EXISTS deliveries INT NOT NULL DEFAULT 0;
ALTER TABLE forge_jobs ADD COLUMN IF NOT EXISTS lease_token TEXT;
ALTER TABLE forge_jobs ADD COLUMN IF NOT EXISTS schedule_id TEXT;
ALTER TABLE forge_jobs ADD COLUMN IF NOT EXISTS last_error TEXT;
ALTER TABLE forge_jobs ADD COLUMN IF NOT EXISTS last_failed_at TIMESTAMPTZ;
DROP INDEX IF EXISTS forge_jobs_claim_idx;
CREATE INDEX IF NOT EXISTS forge_jobs_claim_priority_idx
    ON forge_jobs (priority DESC, available_at, created_at)
    WHERE status = 'pending';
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
    trace_context JSONB,
    last_error TEXT NOT NULL,
    failed_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    deliveries INT NOT NULL DEFAULT 0,
    enqueued_at TIMESTAMPTZ
);
ALTER TABLE forge_jobs_dead ADD COLUMN IF NOT EXISTS enqueued_by JSONB;
ALTER TABLE forge_jobs_dead ADD COLUMN IF NOT EXISTS trace_context JSONB;
ALTER TABLE forge_jobs_dead ADD COLUMN IF NOT EXISTS deliveries INT NOT NULL DEFAULT 0;
ALTER TABLE forge_jobs_dead ADD COLUMN IF NOT EXISTS enqueued_at TIMESTAMPTZ;
"#;

const LEASE_SECS: i64 = 300;

fn map_sqlx(err: sqlx::Error) -> JobError {
    JobError::Message(err.to_string())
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
        sqlx::raw_sql(SCHEMA_SQL)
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
                     priority, unique_key, enqueue_id, trace_context, deliveries, schedule_id)
                 VALUES (
                    $1, $2, $3, $4, $5,
                    COALESCE(
                        to_timestamp(($6::float8) / 1000.0),
                        NOW()
                    ),
                    'pending', $7, $8, $9, $10, 0, $11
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
                           j.deliveries, j.schedule_id",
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
            )) = row
            else {
                return Ok(None);
            };

            let enqueued_by = enqueued_by.and_then(|v| serde_json::from_value::<JobActor>(v).ok());
            let trace_context = trace_context.and_then(|v| serde_json::from_value(v).ok());

            Ok(Some(ClaimedJob {
                envelope: JobEnvelope {
                    id: id.clone(),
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
                ),
            >(
                "DELETE FROM forge_jobs
                 WHERE id = $1 AND lease_token = $2 AND status = 'running'
                 RETURNING id, name, payload, attempt, enqueued_by, trace_context, deliveries",
            )
            .bind(&claim.job_id)
            .bind(&claim.lease_token)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_sqlx)?;
            let Some((id, name, payload, attempt, enqueued_by, trace_context, deliveries)) =
                deleted
            else {
                let _ = tx.rollback().await;
                return Err(JobError::LeaseLost);
            };
            sqlx::query(
                "INSERT INTO forge_jobs_dead
                    (id, name, payload, attempt, enqueued_by, trace_context, last_error,
                     deliveries, enqueued_at)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, NOW())
                 ON CONFLICT (id) DO UPDATE SET
                    last_error = EXCLUDED.last_error,
                    attempt = EXCLUDED.attempt,
                    trace_context = EXCLUDED.trace_context,
                    deliveries = EXCLUDED.deliveries,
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
                ),
            >(
                "SELECT id, name, payload, attempt, enqueued_by, trace_context, last_error
                 FROM forge_jobs_dead ORDER BY failed_at DESC LIMIT 200",
            )
            .fetch_all(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            Ok(rows
                .into_iter()
                .map(
                    |(id, name, payload, attempt, enqueued_by, trace_context, last_error)| {
                        DeadLetter {
                            envelope: JobEnvelope {
                                id,
                                name,
                                payload,
                                attempt: attempt as u32,
                                deliveries: 0,
                                schedule_id: None,
                                enqueued_by: enqueued_by
                                    .and_then(|v| serde_json::from_value::<JobActor>(v).ok()),
                                priority: 0,
                                unique_key: None,
                                enqueue_id: None,
                                trace_context: trace_context
                                    .and_then(|v| serde_json::from_value(v).ok()),
                            },
                            error: last_error,
                        }
                    },
                )
                .collect())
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
                ),
            >(
                "SELECT id, name, payload, attempt, enqueued_by, trace_context
                 FROM forge_jobs_dead WHERE id = $1 FOR UPDATE",
            )
            .bind(id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_sqlx)?;
            let Some((jid, name, payload, _attempt, enqueued_by, trace_context)) = row else {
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
            sqlx::query(
                "INSERT INTO forge_jobs
                    (id, name, payload, attempt, enqueued_by, available_at, status, trace_context,
                     deliveries, schedule_id)
                 VALUES ($1, $2, $3, $4, $5, NOW(), 'pending', $6, 0, NULL)
                 ON CONFLICT (id) DO UPDATE SET
                    name = EXCLUDED.name,
                    payload = EXCLUDED.payload,
                    attempt = EXCLUDED.attempt,
                    enqueued_by = EXCLUDED.enqueued_by,
                    trace_context = EXCLUDED.trace_context,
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
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx)?;
            tx.commit().await.map_err(map_sqlx)?;
            Ok(envelope)
        })
    }
}
