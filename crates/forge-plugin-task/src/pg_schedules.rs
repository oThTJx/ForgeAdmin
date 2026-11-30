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
    enabled BOOLEAN NOT NULL DEFAULT TRUE
);
"#;

type Row = (String, String, String, Value, bool);

fn row_to_spec(r: Row) -> ScheduleSpec {
    let (id, job, cron, payload, enabled) = r;
    ScheduleSpec {
        id,
        job,
        cron,
        payload,
        enabled,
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
        Ok(())
    }
}

impl ScheduleStore for PgScheduleStore {
    fn list(&self) -> ScheduleFuture<'_, Vec<ScheduleSpec>> {
        Box::pin(async move {
            let rows = sqlx::query_as::<_, Row>(
                "SELECT id, job, cron, payload, enabled FROM forge_job_schedules ORDER BY id",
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
                "SELECT id, job, cron, payload, enabled FROM forge_job_schedules WHERE id = $1",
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
                "INSERT INTO forge_job_schedules (id, job, cron, payload, enabled)
                 VALUES ($1,$2,$3,$4,$5)
                 ON CONFLICT (id) DO UPDATE SET
                    job = EXCLUDED.job,
                    cron = EXCLUDED.cron,
                    payload = EXCLUDED.payload,
                    enabled = EXCLUDED.enabled",
            )
            .bind(&spec.id)
            .bind(&spec.job)
            .bind(&spec.cron)
            .bind(&spec.payload)
            .bind(spec.enabled)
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
}
