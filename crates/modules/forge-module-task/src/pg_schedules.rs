//! Postgres-backed [`ScheduleStore`] (product persistence).
#![cfg(feature = "postgres")]

use crate::schedules::{ScheduleFuture, ScheduleResult, ScheduleStore};
use forge_data_postgres::PgDatabase;
use forge_jobs::ScheduleSpec;
use serde_json::Value;

pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_job_schedules (
    id TEXT PRIMARY KEY,
    job TEXT NOT NULL,
    cron TEXT NOT NULL,
    payload JSONB NOT NULL DEFAULT '{}'::jsonb,
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    timezone TEXT NOT NULL DEFAULT 'UTC'
);
ALTER TABLE forge_job_schedules ADD COLUMN IF NOT EXISTS timezone TEXT NOT NULL DEFAULT 'UTC';
"#;

/// Durable fire ledger so multi-instance hosts enqueue each schedule tick once.
pub const FIRE_LEDGER_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_job_schedule_fires (
    schedule_id TEXT NOT NULL,
    fire_minute BIGINT NOT NULL,
    enqueued_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (schedule_id, fire_minute)
);
"#;

type Row = (String, String, String, Value, bool, String);

fn row_to_spec(r: Row) -> ScheduleSpec {
    let (id, job, cron, payload, enabled, timezone) = r;
    ScheduleSpec {
        id,
        job,
        cron,
        payload,
        enabled,
        timezone,
    }
}

#[derive(Clone)]
pub struct PgScheduleStore {
    db: PgDatabase,
}

impl PgScheduleStore {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }

    pub async fn ensure_schema(&self) -> ScheduleResult<()> {
        sqlx::raw_sql(SCHEMA_SQL)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
        sqlx::raw_sql(FIRE_LEDGER_SCHEMA_SQL)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

impl ScheduleStore for PgScheduleStore {
    fn list(&self) -> ScheduleFuture<'_, Vec<ScheduleSpec>> {
        Box::pin(async move {
            let rows = sqlx::query_as::<_, Row>(
                "SELECT id, job, cron, payload, enabled, timezone FROM forge_job_schedules ORDER BY id",
            )
            .fetch_all(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(rows.into_iter().map(row_to_spec).collect())
        })
    }

    fn get(&self, id: String) -> ScheduleFuture<'_, Option<ScheduleSpec>> {
        Box::pin(async move {
            let row = sqlx::query_as::<_, Row>(
                "SELECT id, job, cron, payload, enabled, timezone FROM forge_job_schedules WHERE id = $1",
            )
            .bind(&id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(row.map(row_to_spec))
        })
    }

    fn save(&self, spec: ScheduleSpec) -> ScheduleFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO forge_job_schedules (id, job, cron, payload, enabled, timezone)
                 VALUES ($1,$2,$3,$4,$5,$6)
                 ON CONFLICT (id) DO UPDATE SET
                    job = EXCLUDED.job,
                    cron = EXCLUDED.cron,
                    payload = EXCLUDED.payload,
                    enabled = EXCLUDED.enabled,
                    timezone = EXCLUDED.timezone",
            )
            .bind(&spec.id)
            .bind(&spec.job)
            .bind(&spec.cron)
            .bind(&spec.payload)
            .bind(spec.enabled)
            .bind(&spec.timezone)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    fn delete(&self, id: String) -> ScheduleFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query("DELETE FROM forge_job_schedules WHERE id = $1")
                .bind(&id)
                .execute(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    /// Claim `(schedule_id, UTC minute)` for enqueue. Returns `true` only for the
    /// first successful insert — other replicas see a unique conflict and skip.
    fn try_claim_fire<'a>(
        &'a self,
        schedule_id: &'a str,
        fire_minute: u64,
    ) -> ScheduleFuture<'a, bool> {
        Box::pin(async move {
            let res = sqlx::query(
                "INSERT INTO forge_job_schedule_fires (schedule_id, fire_minute)
                 VALUES ($1, $2)
                 ON CONFLICT DO NOTHING",
            )
            .bind(schedule_id)
            .bind(fire_minute as i64)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(res.rows_affected() > 0)
        })
    }

    fn release_fire<'a>(
        &'a self,
        schedule_id: &'a str,
        fire_minute: u64,
    ) -> ScheduleFuture<'a, ()> {
        Box::pin(async move {
            sqlx::query(
                "DELETE FROM forge_job_schedule_fires
                 WHERE schedule_id = $1 AND fire_minute = $2",
            )
            .bind(schedule_id)
            .bind(fire_minute as i64)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    fn prune_fires(&self, before_minute: u64) -> ScheduleFuture<'_, u64> {
        Box::pin(async move {
            let res = sqlx::query("DELETE FROM forge_job_schedule_fires WHERE fire_minute < $1")
                .bind(before_minute as i64)
                .execute(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
            Ok(res.rows_affected())
        })
    }
}
