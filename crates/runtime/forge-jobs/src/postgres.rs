//! Postgres-backed job queue with lease / visibility timeout (ADR-018).
#![cfg(feature = "postgres")]

use crate::actor::JobActor;
use crate::error::{JobError, JobResult};
use crate::queue::{
    retry_backoff_secs, DeadLetter, JobEnvelope, JobQueue, JobQueueFuture, JobQueueStats,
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
    enqueue_id TEXT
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
DROP INDEX IF EXISTS forge_jobs_claim_idx;
CREATE INDEX IF NOT EXISTS forge_jobs_claim_priority_idx
    ON forge_jobs (priority DESC, available_at, created_at)
    WHERE status = 'pending';
CREATE UNIQUE INDEX IF NOT EXISTS forge_jobs_unique_pending_idx
    ON forge_jobs (unique_key)
    WHERE status = 'pending'
      AND unique_key IS NOT NULL
      AND locked_until IS NULL;

CREATE TABLE IF NOT EXISTS forge_jobs_dead (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    payload JSONB NOT NULL,
    attempt INT NOT NULL,
    enqueued_by JSONB,
    trace_context JSONB,
    last_error TEXT NOT NULL,
    failed_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
ALTER TABLE forge_jobs_dead ADD COLUMN IF NOT EXISTS enqueued_by JSONB;
ALTER TABLE forge_jobs_dead ADD COLUMN IF NOT EXISTS trace_context JSONB;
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
            self.enqueue_with(envelope, EnqueueOptions::default())
                .await
                .map(|_| ())
        })
    }

    fn enqueue_with(
        &self,
        envelope: JobEnvelope,
        options: EnqueueOptions,
    ) -> JobQueueFuture<'_, EnqueueResult> {
        Box::pin(async move {
            let envelope = envelope.apply_options(&options);
            if let Some(key) = options.unique_key.as_deref() {
                let existing = if options.dedupe_running {
                    sqlx::query_as::<_, (String,)>(
                        "SELECT id FROM forge_jobs
                         WHERE unique_key = $1 AND status = 'pending'
                         ORDER BY created_at ASC
                         LIMIT 1",
                    )
                    .bind(key)
                    .fetch_optional(self.db.pool())
                    .await
                    .map_err(map_sqlx)?
                } else {
                    sqlx::query_as::<_, (String,)>(
                        "SELECT id FROM forge_jobs
                         WHERE unique_key = $1
                           AND status = 'pending'
                           AND (locked_until IS NULL OR locked_until < NOW())
                         ORDER BY created_at ASC
                         LIMIT 1",
                    )
                    .bind(key)
                    .fetch_optional(self.db.pool())
                    .await
                    .map_err(map_sqlx)?
                };
                if let Some((job_id,)) = existing {
                    return Ok(EnqueueResult::AlreadyPending { job_id });
                }
            }

            let actor = envelope
                .enqueued_by
                .as_ref()
                .and_then(|a| serde_json::to_value(a).ok());
            let trace = envelope
                .trace_context
                .as_ref()
                .and_then(|t| serde_json::to_value(t).ok());
            let available_at_ms = options.available_at_ms;
            let insert = sqlx::query(
                "INSERT INTO forge_jobs
                    (id, name, payload, attempt, enqueued_by, available_at, status,
                     priority, unique_key, enqueue_id, trace_context)
                 VALUES (
                    $1, $2, $3, $4, $5,
                    COALESCE(
                        to_timestamp(($6::float8) / 1000.0),
                        NOW()
                    ),
                    'pending', $7, $8, $9, $10
                 )
                 ON CONFLICT (id) DO UPDATE SET
                    name = EXCLUDED.name,
                    payload = EXCLUDED.payload,
                    attempt = EXCLUDED.attempt,
                    enqueued_by = EXCLUDED.enqueued_by,
                    available_at = EXCLUDED.available_at,
                    locked_until = NULL,
                    locked_by = NULL,
                    status = 'pending',
                    priority = EXCLUDED.priority,
                    unique_key = EXCLUDED.unique_key,
                    enqueue_id = EXCLUDED.enqueue_id,
                    trace_context = EXCLUDED.trace_context",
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
            .execute(self.db.pool())
            .await;

            match insert {
                Ok(_) => Ok(EnqueueResult::Enqueued {
                    job_id: envelope.id.clone(),
                }),
                Err(err) => {
                    // Race on partial unique pending index.
                    let msg = err.to_string();
                    if msg.contains("forge_jobs_unique_pending_idx") {
                        if let Some(key) = options.unique_key.as_deref() {
                            if let Some((job_id,)) = sqlx::query_as::<_, (String,)>(
                                "SELECT id FROM forge_jobs
                                 WHERE unique_key = $1 AND status = 'pending'
                                 ORDER BY created_at ASC LIMIT 1",
                            )
                            .bind(key)
                            .fetch_optional(self.db.pool())
                            .await
                            .map_err(map_sqlx)?
                            {
                                return Ok(EnqueueResult::AlreadyPending { job_id });
                            }
                        }
                    }
                    Err(map_sqlx(err))
                }
            }
        })
    }

    fn dequeue(&self) -> JobQueueFuture<'_, Option<JobEnvelope>> {
        Box::pin(async move {
            let mut tx = self.db.pool().begin().await.map_err(map_sqlx)?;
            // Claim highest priority among available pending jobs.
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
                ),
            >(
                "WITH candidate AS (
                    SELECT id FROM forge_jobs
                    WHERE status = 'pending'
                      AND available_at <= NOW()
                      AND (locked_until IS NULL OR locked_until < NOW())
                    ORDER BY priority DESC, available_at ASC, created_at ASC
                    FOR UPDATE SKIP LOCKED
                    LIMIT 1
                 )
                 UPDATE forge_jobs j
                 SET locked_until = NOW() + ($1::text || ' seconds')::interval,
                     locked_by = $2
                 FROM candidate c
                 WHERE j.id = c.id
                 RETURNING j.id, j.name, j.payload, j.attempt, j.enqueued_by,
                           j.priority, j.unique_key, j.enqueue_id, j.trace_context",
            )
            .bind(self.lease_secs.to_string())
            .bind(&self.worker_id)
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
            )) = row
            else {
                return Ok(None);
            };

            let enqueued_by = enqueued_by.and_then(|v| serde_json::from_value::<JobActor>(v).ok());
            let trace_context = trace_context.and_then(|v| serde_json::from_value(v).ok());

            Ok(Some(JobEnvelope {
                id,
                name,
                payload,
                attempt: attempt as u32,
                enqueued_by,
                priority,
                unique_key,
                enqueue_id,
                trace_context,
            }))
        })
    }

    fn len(&self) -> JobQueueFuture<'_, usize> {
        Box::pin(async move {
            let (count,): (i64,) =
                sqlx::query_as("SELECT COUNT(*) FROM forge_jobs WHERE status = 'pending'")
                    .fetch_one(self.db.pool())
                    .await
                    .map_err(map_sqlx)?;
            Ok(count as usize)
        })
    }

    fn lease_duration(&self) -> Duration {
        Duration::from_secs(self.lease_secs as u64)
    }

    fn renew<'a>(&'a self, id: &'a str) -> JobQueueFuture<'a, ()> {
        Box::pin(async move {
            let result = sqlx::query(
                "UPDATE forge_jobs
                 SET locked_until = NOW() + ($2::text || ' seconds')::interval
                 WHERE id = $1 AND locked_by = $3 AND status = 'pending'",
            )
            .bind(id)
            .bind(self.lease_secs.to_string())
            .bind(&self.worker_id)
            .execute(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            if result.rows_affected() == 0 {
                return Err(JobError::Denied("lease_lost"));
            }
            Ok(())
        })
    }

    fn complete<'a>(&'a self, id: &'a str) -> JobQueueFuture<'a, ()> {
        Box::pin(async move {
            let result = sqlx::query("DELETE FROM forge_jobs WHERE id = $1 AND locked_by = $2")
                .bind(id)
                .bind(&self.worker_id)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
            if result.rows_affected() == 0 {
                return Err(JobError::Denied("lease_lost"));
            }
            Ok(())
        })
    }

    fn abandon<'a>(
        &'a self,
        envelope: JobEnvelope,
        retry: bool,
        error: &'a str,
    ) -> JobQueueFuture<'a, ()> {
        Box::pin(async move {
            if retry {
                let delay = retry_backoff_secs(envelope.attempt) as i64;
                let actor = envelope
                    .enqueued_by
                    .as_ref()
                    .and_then(|a| serde_json::to_value(a).ok());
                let result = sqlx::query(
                    "UPDATE forge_jobs SET
                        attempt = $2,
                        payload = $3,
                        name = $4,
                        enqueued_by = $5,
                        available_at = NOW() + ($6::text || ' seconds')::interval,
                        locked_until = NULL,
                        locked_by = NULL,
                        status = 'pending'
                     WHERE id = $1 AND locked_by = $7 AND status = 'pending'",
                )
                .bind(&envelope.id)
                .bind(envelope.attempt as i32)
                .bind(&envelope.payload)
                .bind(&envelope.name)
                .bind(actor)
                .bind(delay.to_string())
                .bind(&self.worker_id)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                if result.rows_affected() == 0 {
                    return Err(JobError::Denied("lease_lost"));
                }
                return Ok(());
            }

            let mut tx = self.db.pool().begin().await.map_err(map_sqlx)?;
            // Only the current lease holder may dead-letter; otherwise another
            // worker owns the job now.
            let deleted = sqlx::query("DELETE FROM forge_jobs WHERE id = $1 AND locked_by = $2")
                .bind(&envelope.id)
                .bind(&self.worker_id)
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx)?;
            if deleted.rows_affected() == 0 {
                let _ = tx.rollback().await;
                return Err(JobError::Denied("lease_lost"));
            }
            let actor = envelope
                .enqueued_by
                .as_ref()
                .and_then(|a| serde_json::to_value(a).ok());
            let trace = envelope
                .trace_context
                .as_ref()
                .and_then(|t| serde_json::to_value(t).ok());
            sqlx::query(
                "INSERT INTO forge_jobs_dead
                    (id, name, payload, attempt, enqueued_by, trace_context, last_error)
                 VALUES ($1, $2, $3, $4, $5, $6, $7)
                 ON CONFLICT (id) DO UPDATE SET
                    last_error = EXCLUDED.last_error,
                    attempt = EXCLUDED.attempt,
                    trace_context = EXCLUDED.trace_context,
                    failed_at = NOW()",
            )
            .bind(&envelope.id)
            .bind(&envelope.name)
            .bind(&envelope.payload)
            .bind(envelope.attempt as i32)
            .bind(actor)
            .bind(trace)
            .bind(error)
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
                   AND locked_until IS NULL
                   AND available_at <= NOW()",
            )
            .fetch_one(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            let (running,): (i64,) = sqlx::query_as(
                "SELECT COUNT(*) FROM forge_jobs
                 WHERE status = 'pending' AND locked_until IS NOT NULL AND locked_until > NOW()",
            )
            .fetch_one(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            let (retrying,): (i64,) = sqlx::query_as(
                "SELECT COUNT(*) FROM forge_jobs
                 WHERE status = 'pending'
                   AND locked_until IS NULL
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
                    (id, name, payload, attempt, enqueued_by, available_at, status, trace_context)
                 VALUES ($1, $2, $3, $4, $5, NOW(), 'pending', $6)
                 ON CONFLICT (id) DO UPDATE SET
                    name = EXCLUDED.name,
                    payload = EXCLUDED.payload,
                    attempt = EXCLUDED.attempt,
                    enqueued_by = EXCLUDED.enqueued_by,
                    trace_context = EXCLUDED.trace_context,
                    available_at = NOW(),
                    locked_until = NULL,
                    locked_by = NULL,
                    status = 'pending'",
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
