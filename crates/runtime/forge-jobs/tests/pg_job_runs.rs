//! Ignored by default. Run with:
//! `FORGE_DATABASE_URL=postgres://... cargo test -p forge-jobs --features postgres --test pg_job_runs -- --ignored`

#![cfg(feature = "postgres")]

use forge_jobs::{
    run_id, JobRun, JobRunListQuery, JobRunStatus, JobRunStore, PgJobRunStore,
};
use forge_data_postgres::PgDatabase;
use std::sync::{Arc, OnceLock};
use tokio::sync::{Mutex, MutexGuard};

async fn pg_jobs_lock() -> MutexGuard<'static, ()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(())).lock().await
}

fn database_url() -> Option<String> {
    std::env::var("FORGE_DATABASE_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn pg_run_store_start_finish_list() {
    let _guard = pg_jobs_lock().await;
    let url = database_url().expect("FORGE_DATABASE_URL");
    let db = PgDatabase::connect(&url).await.expect("connect");
    let store = Arc::new(PgJobRunStore::new(db.clone()));
    store.ensure_schema().await.expect("schema");
    sqlx::query("DELETE FROM forge_job_runs")
        .execute(db.pool())
        .await
        .expect("truncate");

    let id = run_id("job-pg", 1);
    store
        .start(JobRun {
            id: id.clone(),
            job_id: "job-pg".into(),
            name: "demo.echo".into(),
            attempt: 1,
            delivery: 1,
            worker_id: "w-pg".into(),
            status: JobRunStatus::Running,
            scheduled_for: None,
            started_at: 1_700_000_000,
            finished_at: None,
            duration_ms: None,
            error: None,
            trace_id: None,
            schedule_id: None,
        })
        .await
        .expect("start");
    store
        .finish(&id, JobRunStatus::Succeeded, 1_700_000_010, 10, None)
        .await
        .expect("finish");

    let got = store.get(id.clone()).await.expect("get").expect("row");
    assert_eq!(got.status, JobRunStatus::Succeeded);
    assert_eq!(got.duration_ms, Some(10));
    assert_eq!(got.delivery, 1);

    let list = store
        .list(JobRunListQuery {
            status: Some(JobRunStatus::Succeeded),
            name: Some("demo.echo".into()),
            job_id: None,
            limit: 50,
            offset: 0,
        })
        .await
        .expect("list");
    assert_eq!(list.total, 1);
    assert_eq!(list.items[0].id, id);

    let purged = store.purge_finished(1_700_000_020).await.expect("purge");
    assert_eq!(purged, 1);
    assert!(store.get(id).await.expect("get after purge").is_none());
}
