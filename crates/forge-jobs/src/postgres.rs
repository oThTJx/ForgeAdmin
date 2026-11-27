//! Postgres-backed job queue (ADR-018).
#![cfg(feature = "postgres")]

use crate::actor::JobActor;
use crate::error::{JobError, JobResult};
use crate::queue::{JobEnvelope, JobQueue, JobQueueFuture};
use forge_data_postgres::PgDatabase;
use serde_json::Value as JsonValue;

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_jobs (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    payload JSONB NOT NULL,
    attempt INT NOT NULL,
    enqueued_by JSONB,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS forge_jobs_created_idx ON forge_jobs (created_at);
ALTER TABLE forge_jobs ADD COLUMN IF NOT EXISTS enqueued_by JSONB;
"#;

fn map_sqlx(err: sqlx::Error) -> JobError {
    JobError::Message(err.to_string())
}

#[derive(Clone)]
pub struct PgJobQueue {
    db: PgDatabase,
}

impl PgJobQueue {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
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
            let actor = envelope
                .enqueued_by
                .as_ref()
                .and_then(|a| serde_json::to_value(a).ok());
            sqlx::query(
                "INSERT INTO forge_jobs (id, name, payload, attempt, enqueued_by)
                 VALUES ($1, $2, $3, $4, $5)",
            )
            .bind(&envelope.id)
            .bind(&envelope.name)
            .bind(&envelope.payload)
            .bind(envelope.attempt as i32)
            .bind(actor)
            .execute(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            Ok(())
        })
    }

    fn dequeue(&self) -> JobQueueFuture<'_, Option<JobEnvelope>> {
        Box::pin(async move {
            let mut tx = self.db.pool().begin().await.map_err(map_sqlx)?;
            let row = sqlx::query_as::<_, (String, String, JsonValue, i32, Option<JsonValue>)>(
                "SELECT id, name, payload, attempt, enqueued_by
                 FROM forge_jobs
                 ORDER BY created_at ASC
                 FOR UPDATE SKIP LOCKED
                 LIMIT 1",
            )
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_sqlx)?;

            let Some((id, name, payload, attempt, enqueued_by)) = row else {
                tx.commit().await.map_err(map_sqlx)?;
                return Ok(None);
            };

            sqlx::query("DELETE FROM forge_jobs WHERE id = $1")
                .bind(&id)
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx)?;
            tx.commit().await.map_err(map_sqlx)?;

            let enqueued_by = enqueued_by.and_then(|v| serde_json::from_value::<JobActor>(v).ok());

            Ok(Some(JobEnvelope {
                id,
                name,
                payload,
                attempt: attempt as u32,
                enqueued_by,
            }))
        })
    }

    fn len(&self) -> JobQueueFuture<'_, usize> {
        Box::pin(async move {
            let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM forge_jobs")
                .fetch_one(self.db.pool())
                .await
                .map_err(map_sqlx)?;
            Ok(count as usize)
        })
    }
}
