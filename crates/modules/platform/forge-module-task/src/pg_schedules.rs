//! Postgres-backed [`ScheduleStore`] (product persistence).
#![cfg(feature = "postgres")]

use crate::schedules::{DueSchedule, ScheduleFuture, ScheduleResult, ScheduleStore};
use forge_data_postgres::PgDatabase;
use forge_jobs::{MisfirePolicy, ScheduleSpec};
use serde_json::Value;

pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_job_schedules (
    id TEXT PRIMARY KEY,
    job TEXT NOT NULL,
    cron TEXT NOT NULL,
    payload JSONB NOT NULL DEFAULT '{}'::jsonb,
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    timezone TEXT NOT NULL DEFAULT 'UTC',
    priority INT NOT NULL DEFAULT 0,
    misfire_policy TEXT NOT NULL DEFAULT 'catch_up_once',
    next_fire_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    leased_until TIMESTAMPTZ,
    lease_token TEXT,
    last_fire_at TIMESTAMPTZ,
    last_error TEXT,
    last_error_at TIMESTAMPTZ,
    needs_rebaseline BOOLEAN NOT NULL DEFAULT FALSE,
    enqueued_by JSONB
);
ALTER TABLE forge_job_schedules ADD COLUMN IF NOT EXISTS enqueued_by JSONB;
CREATE INDEX IF NOT EXISTS forge_job_schedules_due_idx
    ON forge_job_schedules (next_fire_at) WHERE enabled;
"#;

type Row = (
    String,
    String,
    String,
    Value,
    bool,
    String,
    i32,
    String,
    i64,
    Option<i64>,
    Option<String>,
    Option<Value>,
);

fn row_to_spec(r: Row) -> ScheduleSpec {
    let (
        id,
        job,
        cron,
        payload,
        enabled,
        timezone,
        priority,
        misfire,
        next,
        last,
        error,
        enqueued_by,
    ) = r;
    ScheduleSpec {
        id,
        job,
        cron,
        payload,
        enabled,
        timezone,
        priority,
        misfire_policy: if misfire == "skip" {
            MisfirePolicy::Skip
        } else {
            MisfirePolicy::CatchUpOnce
        },
        next_fire_at_unix: u64::try_from(next).ok(),
        last_fire_at_unix: last.and_then(|value| u64::try_from(value).ok()),
        last_error: error,
        enqueued_by: enqueued_by.and_then(|value| serde_json::from_value(value).ok()),
    }
}

const SELECT_COLUMNS: &str = "id, job, cron, payload, enabled, timezone, priority,
    misfire_policy, EXTRACT(EPOCH FROM next_fire_at)::BIGINT,
    EXTRACT(EPOCH FROM last_fire_at)::BIGINT, last_error, enqueued_by";

const RETURNING_COLUMNS: &str = "s.id, s.job, s.cron, s.payload, s.enabled, s.timezone,
    s.priority, s.misfire_policy, EXTRACT(EPOCH FROM s.next_fire_at)::BIGINT,
    EXTRACT(EPOCH FROM s.last_fire_at)::BIGINT, s.last_error, s.enqueued_by";

#[derive(Clone)]
pub struct PgScheduleStore {
    db: PgDatabase,
}

impl PgScheduleStore {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }

    pub async fn ensure_schema(&self) -> ScheduleResult<()> {
        sqlx::raw_sql(sqlx::AssertSqlSafe(SCHEMA_SQL))
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Move migration-backfilled `next_fire_at` values into the future without
    /// firing a burst. Only rows marked by migration 26 are touched, so a
    /// normal restart never skips a genuinely missed first fire.
    pub async fn ensure_next_fire(&self, now: u64) -> ScheduleResult<()> {
        let rows = sqlx::query_as::<_, (String, String, String)>(
            "SELECT id, cron, timezone FROM forge_job_schedules
             WHERE needs_rebaseline",
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(|e| e.to_string())?;
        for (id, cron, timezone) in rows {
            let spec = ScheduleSpec {
                id: id.clone(),
                job: String::new(),
                cron,
                payload: Value::Null,
                enabled: true,
                timezone,
                priority: 0,
                misfire_policy: MisfirePolicy::CatchUpOnce,
                next_fire_at_unix: None,
                last_fire_at_unix: None,
                last_error: None,
                enqueued_by: None,
            };
            match spec.next_occurrence(now) {
                Ok(Some(next)) => {
                    sqlx::query(
                        "UPDATE forge_job_schedules
                         SET next_fire_at = to_timestamp($2),
                             last_error = NULL,
                             last_error_at = NULL,
                             needs_rebaseline = FALSE
                         WHERE id = $1",
                    )
                    .bind(&id)
                    .bind(next as i64)
                    .execute(self.db.pool())
                    .await
                    .map_err(|e| e.to_string())?;
                }
                Ok(None) | Err(_) => {
                    let error = "invalid cron while initializing next_fire_at";
                    sqlx::query(
                        "UPDATE forge_job_schedules
                         SET next_fire_at = NOW() + interval '1 minute',
                             last_error = $2,
                             last_error_at = NOW(),
                             needs_rebaseline = FALSE
                         WHERE id = $1",
                    )
                    .bind(&id)
                    .bind(error)
                    .execute(self.db.pool())
                    .await
                    .map_err(|e| e.to_string())?;
                }
            }
        }
        Ok(())
    }
}

/// Tenant that owns a schedule, derived from its saved enqueuing principal
/// (`enqueued_by.attrs.tenant`, ADR-031 §7). The scheduler itself runs wide.
fn schedule_tenant(spec: &ScheduleSpec) -> Option<String> {
    spec.enqueued_by
        .as_ref()
        .and_then(|actor| actor.attrs.get(forge_kernel::core::TENANT_ATTR))
        .cloned()
}

/// Current tenant filter for admin-facing schedule access. `Global` (platform)
/// and context-free boot/test paths see every schedule.
fn tenant_filter() -> Option<String> {
    forge_kernel::core::current_tenant_id().map(|tenant| tenant.as_str().to_string())
}

impl ScheduleStore for PgScheduleStore {
    fn list(&self) -> ScheduleFuture<'_, Vec<ScheduleSpec>> {
        Box::pin(async move {
            let tenant = tenant_filter();
            let rows = sqlx::query_as::<_, Row>(sqlx::AssertSqlSafe(format!(
                "SELECT {SELECT_COLUMNS} FROM forge_job_schedules
                 WHERE ($1::text IS NULL OR enqueued_by->'attrs'->>'tenant' = $1)
                 ORDER BY id"
            )))
            .bind(tenant)
            .fetch_all(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(rows.into_iter().map(row_to_spec).collect())
        })
    }

    fn get(&self, id: String) -> ScheduleFuture<'_, Option<ScheduleSpec>> {
        Box::pin(async move {
            let tenant = tenant_filter();
            let row = sqlx::query_as::<_, Row>(sqlx::AssertSqlSafe(format!(
                "SELECT {SELECT_COLUMNS} FROM forge_job_schedules
                 WHERE id = $1
                   AND ($2::text IS NULL OR enqueued_by->'attrs'->>'tenant' = $2)"
            )))
            .bind(&id)
            .bind(tenant)
            .fetch_optional(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(row.map(row_to_spec))
        })
    }

    fn save(&self, spec: ScheduleSpec) -> ScheduleFuture<'_, ()> {
        Box::pin(async move {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            // Tenant admins may only save schedules that fire in their own
            // tenant; platform `Global` (and context-free boot paths) may save
            // any principal.
            if let Some(current) = tenant_filter() {
                if schedule_tenant(&spec).as_deref() != Some(current.as_str()) {
                    return Err("schedule tenant must match the caller tenant".to_string());
                }
            }
            let existing = sqlx::query_as::<_, (String, String, bool, Option<String>)>(
                "SELECT cron, timezone, enabled, enqueued_by->'attrs'->>'tenant'
                 FROM forge_job_schedules WHERE id = $1",
            )
            .bind(&spec.id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            if let (Some(current), Some((_, _, _, Some(stored)))) =
                (tenant_filter(), existing.as_ref())
            {
                if stored != &current {
                    return Err("schedule belongs to another tenant".to_string());
                }
            }
            let changed = existing
                .as_ref()
                .map(|(cron, timezone, enabled, _)| {
                    *cron != spec.cron || *timezone != spec.timezone || *enabled != spec.enabled
                })
                .unwrap_or(true);
            let mut next = spec;
            if changed {
                next.next_fire_at_unix = None;
            }
            if next.next_fire_at_unix.is_none() {
                next.next_fire_at_unix = match next.next_occurrence(now)? {
                    Some(value) => Some(value),
                    None => return Err("cron has no occurrence within 8 years".into()),
                };
            }
            let next_fire = next.next_fire_at_unix.unwrap_or(now) as i64;
            let policy = match next.misfire_policy {
                MisfirePolicy::CatchUpOnce => "catch_up_once",
                MisfirePolicy::Skip => "skip",
            };
            sqlx::query(
                "INSERT INTO forge_job_schedules
                    (id, job, cron, payload, enabled, timezone, priority, misfire_policy,
                     next_fire_at, enqueued_by)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,to_timestamp($9),$11)
                 ON CONFLICT (id) DO UPDATE SET
                    job = EXCLUDED.job,
                    cron = EXCLUDED.cron,
                    payload = EXCLUDED.payload,
                    enabled = EXCLUDED.enabled,
                    timezone = EXCLUDED.timezone,
                    priority = EXCLUDED.priority,
                    misfire_policy = EXCLUDED.misfire_policy,
                    next_fire_at = EXCLUDED.next_fire_at,
                    enqueued_by = EXCLUDED.enqueued_by,
                    lease_token = CASE WHEN $10 THEN NULL ELSE forge_job_schedules.lease_token END,
                    leased_until = CASE WHEN $10 THEN NULL ELSE forge_job_schedules.leased_until END",
            )
            .bind(&next.id)
            .bind(&next.job)
            .bind(&next.cron)
            .bind(&next.payload)
            .bind(next.enabled)
            .bind(&next.timezone)
            .bind(next.priority)
            .bind(policy)
            .bind(next_fire)
            .bind(changed)
            .bind(
                next.enqueued_by
                    .as_ref()
                    .map(serde_json::to_value)
                    .transpose()
                    .map_err(|e| e.to_string())?,
            )
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    fn delete(&self, id: String) -> ScheduleFuture<'_, ()> {
        Box::pin(async move {
            let tenant = tenant_filter();
            sqlx::query(
                "DELETE FROM forge_job_schedules
                 WHERE id = $1
                   AND ($2::text IS NULL OR enqueued_by->'attrs'->>'tenant' = $2)",
            )
            .bind(&id)
            .bind(tenant)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    fn claim_due(&self, now: u64, limit: usize) -> ScheduleFuture<'_, Vec<DueSchedule>> {
        Box::pin(async move {
            if limit == 0 {
                return Ok(Vec::new());
            }
            let token = uuid::Uuid::new_v4().to_string();
            let mut tx = self.db.pool().begin().await.map_err(|e| e.to_string())?;
            let rows = sqlx::query_as::<_, Row>(sqlx::AssertSqlSafe(format!(
                "WITH candidate AS (
                    SELECT id FROM forge_job_schedules
                    WHERE enabled
                      AND next_fire_at <= to_timestamp($1)
                      AND (leased_until IS NULL OR leased_until <= to_timestamp($1))
                    ORDER BY next_fire_at, id
                    FOR UPDATE SKIP LOCKED
                    LIMIT $2
                 )
                 UPDATE forge_job_schedules s
                 SET leased_until = to_timestamp($1) + interval '60 seconds',
                     lease_token = $3
                 FROM candidate c
                 WHERE s.id = c.id
                 RETURNING {RETURNING_COLUMNS}"
            )))
            .bind(now as i64)
            .bind(limit as i64)
            .bind(&token)
            .fetch_all(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
            tx.commit().await.map_err(|e| e.to_string())?;
            Ok(rows
                .into_iter()
                .map(|row| {
                    let fire_at = row.8 as u64;
                    let spec = row_to_spec(row);
                    DueSchedule {
                        spec,
                        fire_at_unix: fire_at,
                        lease_token: token.clone(),
                    }
                })
                .collect())
        })
    }

    fn mark_fired<'a>(
        &'a self,
        id: &'a str,
        token: &'a str,
        fire_at: u64,
        next_fire: u64,
    ) -> ScheduleFuture<'a, ()> {
        Box::pin(async move {
            let res = sqlx::query(
                "UPDATE forge_job_schedules
                 SET next_fire_at = to_timestamp($4),
                     last_fire_at = to_timestamp($3),
                     last_error = NULL,
                     last_error_at = NULL,
                     leased_until = NULL,
                     lease_token = NULL
                 WHERE id = $1 AND lease_token = $2 AND leased_until > NOW()",
            )
            .bind(id)
            .bind(token)
            .bind(fire_at as i64)
            .bind(next_fire as i64)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            if res.rows_affected() == 0 {
                return Err("lease_lost".into());
            }
            Ok(())
        })
    }

    fn release_due<'a>(&'a self, id: &'a str, token: &'a str) -> ScheduleFuture<'a, ()> {
        Box::pin(async move {
            let res = sqlx::query(
                "UPDATE forge_job_schedules
                 SET leased_until = NULL, lease_token = NULL
                 WHERE id = $1 AND lease_token = $2 AND leased_until > NOW()",
            )
            .bind(id)
            .bind(token)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            if res.rows_affected() == 0 {
                return Err("lease_lost".into());
            }
            Ok(())
        })
    }

    fn record_error<'a>(&'a self, id: &'a str, message: &'a str) -> ScheduleFuture<'a, ()> {
        Box::pin(async move {
            sqlx::query(
                "UPDATE forge_job_schedules
                 SET last_error = $2, last_error_at = NOW()
                 WHERE id = $1",
            )
            .bind(id)
            .bind(message)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn store() -> Option<PgScheduleStore> {
        let url = std::env::var("FORGE_DATABASE_URL").ok()?;
        let db = PgDatabase::connect(&url).await.expect("connect");
        let store = PgScheduleStore::new(db);
        store.ensure_schema().await.expect("schema");
        Some(store)
    }

    fn spec(id: &str) -> ScheduleSpec {
        ScheduleSpec {
            id: id.into(),
            job: "demo.echo".into(),
            cron: "* * * * *".into(),
            payload: serde_json::json!({}),
            enabled: true,
            timezone: "UTC".into(),
            priority: 0,
            misfire_policy: MisfirePolicy::CatchUpOnce,
            next_fire_at_unix: None,
            last_fire_at_unix: None,
            last_error: None,
            enqueued_by: None,
        }
    }

    async fn make_due(store: &PgScheduleStore, id: &str) {
        store.save(spec(id)).await.unwrap();
        sqlx::query(
            "UPDATE forge_job_schedules SET next_fire_at = NOW() - interval '1 second'
             WHERE id = $1",
        )
        .bind(id)
        .execute(store.db.pool())
        .await
        .unwrap();
    }

    #[tokio::test]
    #[ignore = "requires FORGE_DATABASE_URL"]
    async fn pg_schedule_claim_mark_and_release() {
        let Some(store) = store().await else {
            return;
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let id = format!("pg_sched_{now}");
        let _ = store.delete(id.clone()).await;
        make_due(&store, &id).await;

        let due = store.claim_due(now + 2, 10).await.unwrap();
        let due = due.into_iter().find(|d| d.spec.id == id).expect("due");
        assert!(store
            .claim_due(now + 2, 10)
            .await
            .unwrap()
            .iter()
            .all(|d| d.spec.id != id));

        store
            .mark_fired(&id, &due.lease_token, due.fire_at_unix, now + 60)
            .await
            .unwrap();
        let saved = store.get(id.clone()).await.unwrap().expect("saved");
        assert!(saved.next_fire_at_unix.unwrap() > now);

        let _ = store.delete(id).await;
    }

    #[tokio::test]
    #[ignore = "requires FORGE_DATABASE_URL"]
    async fn pg_mark_fired_after_schedule_lease_expiry_is_rejected() {
        let Some(store) = store().await else {
            return;
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let id = format!("pg_sched_exp_{now}");
        let _ = store.delete(id.clone()).await;
        make_due(&store, &id).await;
        let due = store
            .claim_due(now + 2, 10)
            .await
            .unwrap()
            .into_iter()
            .find(|d| d.spec.id == id)
            .expect("due");
        sqlx::query(
            "UPDATE forge_job_schedules SET leased_until = NOW() - interval '1 second'
             WHERE id = $1",
        )
        .bind(&id)
        .execute(store.db.pool())
        .await
        .unwrap();

        let error = store
            .mark_fired(&id, &due.lease_token, due.fire_at_unix, now + 60)
            .await
            .expect_err("expired lease");
        assert_eq!(error, "lease_lost");
        let _ = store.delete(id).await;
    }

    #[tokio::test]
    #[ignore = "requires FORGE_DATABASE_URL"]
    async fn pg_claim_due_is_exclusive_across_replicas() {
        let Some(store) = store().await else {
            return;
        };
        let replica = PgScheduleStore::new(store.db.clone());
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let id = format!("pg_sched_excl_{now}");
        let _ = store.delete(id.clone()).await;
        make_due(&store, &id).await;

        let first = store.claim_due(now + 2, 10).await.unwrap();
        assert!(first.iter().any(|d| d.spec.id == id));
        let second = replica.claim_due(now + 2, 10).await.unwrap();
        assert!(
            second.iter().all(|d| d.spec.id != id),
            "a leased schedule must not be claimed by another replica"
        );
        let _ = store.delete(id).await;
    }

    #[tokio::test]
    #[ignore = "requires FORGE_DATABASE_URL"]
    async fn pg_release_due_allows_retry() {
        let Some(store) = store().await else {
            return;
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let id = format!("pg_sched_retry_{now}");
        let _ = store.delete(id.clone()).await;
        make_due(&store, &id).await;

        let first = store
            .claim_due(now + 2, 10)
            .await
            .unwrap()
            .into_iter()
            .find(|d| d.spec.id == id)
            .expect("due");
        store.release_due(&id, &first.lease_token).await.unwrap();
        let second = store
            .claim_due(now + 15, 10)
            .await
            .unwrap()
            .into_iter()
            .find(|d| d.spec.id == id)
            .expect("released schedule must be claimable");
        assert_ne!(first.lease_token, second.lease_token);
        let _ = store.delete(id).await;
    }
}
