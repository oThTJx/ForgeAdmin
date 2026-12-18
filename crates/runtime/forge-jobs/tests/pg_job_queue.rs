//! Ignored by default. Run with:
//! `FORGE_DATABASE_URL=postgres://... cargo test -p forge-jobs --features postgres -- --ignored`

#![cfg(feature = "postgres")]

use forge_data::{Executor, Statement, Value};
use forge_data_postgres::PgDatabase;
use forge_jobs::{
    JobDefinition, JobError, JobFuture, JobHandler, JobInvokeContext, JobOutcome, JobPrincipal,
    JobQueue, JobRegistry, JobWorker, PgJobQueue,
};
use serde_json::json;
use std::sync::{Arc, OnceLock};
use tokio::sync::{Mutex, MutexGuard};

/// Serialize tests that truncate shared `forge_jobs*` tables.
async fn pg_jobs_lock() -> MutexGuard<'static, ()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(())).lock().await
}

struct OkJob;

impl JobHandler for OkJob {
    fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move { Ok(ctx.payload) })
    }
}

struct FailJob;

impl JobHandler for FailJob {
    fn invoke<'a>(&'a self, _ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move { Err(JobError::Message("boom".into())) })
    }
}

async fn dead_count(db: &PgDatabase, id: &str) -> i64 {
    let row = db
        .fetch_one(Statement::new(
            "SELECT COUNT(*) AS count FROM forge_jobs_dead WHERE id = $1",
            vec![Value::String(id.to_string())],
        ))
        .await
        .expect("dead count")
        .expect("row");
    match row.get("count") {
        Some(Value::I64(n)) => *n,
        other => panic!("unexpected count: {other:?}"),
    }
}

fn database_url() -> Option<String> {
    std::env::var("FORGE_DATABASE_URL")
        .ok()
        .filter(|s| !s.is_empty())
}

async fn reset_job_tables(db: &PgDatabase) {
    db.execute(Statement::new("DELETE FROM forge_jobs", vec![]))
        .await
        .expect("truncate jobs");
    db.execute(Statement::new("DELETE FROM forge_jobs_dead", vec![]))
        .await
        .expect("truncate dead letters");
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn pg_job_queue_enqueue_drain() {
    let _guard = pg_jobs_lock().await;
    let url = database_url().expect("FORGE_DATABASE_URL");
    let db = PgDatabase::connect(&url).await.expect("connect");
    let queue = Arc::new(PgJobQueue::new(db.clone()));
    queue.ensure_schema().await.expect("schema");
    reset_job_tables(&db).await;

    let job_name = format!("pg_smoke_{}", uuid::Uuid::new_v4());
    let mut reg = JobRegistry::new();
    reg.register(JobDefinition::new(job_name.clone()), Arc::new(OkJob))
        .expect("register");
    let worker = JobWorker::new(reg, queue.clone());
    let principal = JobPrincipal::anonymous();
    worker
        .enqueue(&principal, job_name, json!({"via": "pg"}))
        .await
        .unwrap();
    assert_eq!(queue.len().await.unwrap(), 1);
    let outcomes = worker.drain(&principal).await;
    assert_eq!(outcomes, vec![JobOutcome::Succeeded]);
    assert_eq!(queue.len().await.unwrap(), 0);
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn pg_terminal_failure_moves_to_dead_letter() {
    let _guard = pg_jobs_lock().await;
    let url = database_url().expect("FORGE_DATABASE_URL");
    let db = PgDatabase::connect(&url).await.expect("connect");
    let queue = Arc::new(PgJobQueue::new(db.clone()));
    queue.ensure_schema().await.expect("schema");
    reset_job_tables(&db).await;

    let job_name = format!("pg_fail_{}", uuid::Uuid::new_v4());
    let mut reg = JobRegistry::new();
    reg.register(
        JobDefinition::new(job_name.clone()).retryable(false),
        Arc::new(FailJob),
    )
    .expect("register");
    let worker = JobWorker::new(reg, queue.clone());
    let principal = JobPrincipal::anonymous();
    let env = worker
        .enqueue(&principal, job_name, json!({"x": 1}))
        .await
        .expect("enqueue");

    assert!(matches!(
        worker.run_once(&principal).await.expect("run"),
        JobOutcome::Failed { .. }
    ));
    assert_eq!(queue.len().await.unwrap(), 0);
    assert_eq!(dead_count(&db, &env.id).await, 1);
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn pg_retry_requeues_with_backoff_then_dead_letters() {
    let _guard = pg_jobs_lock().await;
    let url = database_url().expect("FORGE_DATABASE_URL");
    let db = PgDatabase::connect(&url).await.expect("connect");
    let queue = Arc::new(PgJobQueue::new(db.clone()));
    queue.ensure_schema().await.expect("schema");
    reset_job_tables(&db).await;

    let job_name = format!("pg_retry_{}", uuid::Uuid::new_v4());
    let mut reg = JobRegistry::new();
    reg.register(
        JobDefinition::new(job_name.clone())
            .retryable(true)
            .max_attempts(2),
        Arc::new(FailJob),
    )
    .expect("register");
    let worker = JobWorker::new(reg, queue.clone());
    let principal = JobPrincipal::anonymous();
    let env = worker
        .enqueue(&principal, job_name, json!({"x": 1}))
        .await
        .expect("enqueue");

    assert!(matches!(
        worker.run_once(&principal).await.expect("first"),
        JobOutcome::Failed { .. }
    ));
    // Still pending for attempt 2, but delayed by backoff.
    assert_eq!(queue.len().await.unwrap(), 1);
    assert_eq!(dead_count(&db, &env.id).await, 0);
    assert_eq!(queue.dequeue().await.unwrap().map(|e| e.envelope.id), None);

    tokio::time::sleep(std::time::Duration::from_millis(2100)).await;
    assert!(matches!(
        worker.run_once(&principal).await.expect("second"),
        JobOutcome::Failed { .. }
    ));
    assert_eq!(queue.len().await.unwrap(), 0);
    assert_eq!(dead_count(&db, &env.id).await, 1);
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn pg_renew_extends_lease_and_stale_worker_cannot_complete() {
    let _guard = pg_jobs_lock().await;
    let url = database_url().expect("FORGE_DATABASE_URL");
    let db = PgDatabase::connect(&url).await.expect("connect");
    let queue = Arc::new(PgJobQueue::new(db.clone()).with_lease_secs(1));
    let stale = Arc::new(PgJobQueue::new(db.clone()).with_lease_secs(1));
    queue.ensure_schema().await.expect("schema");
    reset_job_tables(&db).await;

    let job_name = format!("pg_renew_{}", uuid::Uuid::new_v4());
    let mut reg = JobRegistry::new();
    reg.register(JobDefinition::new(job_name.clone()), Arc::new(OkJob))
        .expect("register");
    let worker = JobWorker::new(reg, queue.clone());
    let principal = JobPrincipal::anonymous();
    worker
        .enqueue(&principal, job_name, json!({"x": 1}))
        .await
        .expect("enqueue");

    let claimed = queue.dequeue().await.expect("dequeue").expect("claimed");
    tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
    queue.renew(&claimed.claim).await.expect("renew");
    assert!(
        queue.dequeue().await.expect("dequeue").is_none(),
        "renewed lease must not be reclaimed"
    );
    stale
        .complete(&claimed.claim)
        .await
        .expect_err("stale worker must not complete another lease");
    queue
        .complete(&claimed.claim)
        .await
        .expect("owner complete");
    assert_eq!(queue.len().await.unwrap(), 0);
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn pg_lease_prevents_double_claim() {
    let _guard = pg_jobs_lock().await;
    let url = database_url().expect("FORGE_DATABASE_URL");
    let db = PgDatabase::connect(&url).await.expect("connect");
    let queue = Arc::new(PgJobQueue::new(db.clone()));
    queue.ensure_schema().await.expect("schema");
    reset_job_tables(&db).await;

    let job_name = format!("pg_lease_{}", uuid::Uuid::new_v4());
    let mut reg = JobRegistry::new();
    reg.register(JobDefinition::new(job_name.clone()), Arc::new(OkJob))
        .expect("register");
    let worker = JobWorker::new(reg, queue.clone());
    let principal = JobPrincipal::anonymous();
    worker
        .enqueue(&principal, job_name, json!({"x": 1}))
        .await
        .expect("enqueue");

    let claimed = queue.dequeue().await.expect("dequeue").expect("claimed");
    assert_eq!(claimed.envelope.attempt, 1);
    assert!(
        queue.dequeue().await.expect("second dequeue").is_none(),
        "leased job must not be claimed twice"
    );

    queue
        .abandon(claimed.claim, true, "test retry")
        .await
        .expect("requeue");
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    assert!(
        queue.dequeue().await.expect("third dequeue").is_some(),
        "released job must be claimable after backoff"
    );
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn pg_claim_token_fences_stale_complete() {
    let _guard = pg_jobs_lock().await;
    let url = database_url().expect("FORGE_DATABASE_URL");
    let db = PgDatabase::connect(&url).await.expect("connect");
    let queue = PgJobQueue::new(db.clone()).with_lease_secs(1);
    queue.ensure_schema().await.expect("schema");
    reset_job_tables(&db).await;

    queue
        .enqueue(forge_jobs::JobEnvelope::new(
            forge_jobs::TenantScope::Global,
            "pg_fence",
            json!({}),
        ))
        .await
        .expect("enqueue");
    let first = queue.dequeue().await.expect("dequeue").expect("first");
    tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
    let second = queue.dequeue().await.expect("dequeue").expect("second");
    assert_ne!(first.claim.lease_token, second.claim.lease_token);
    assert!(matches!(
        queue.complete(&first.claim).await,
        Err(JobError::LeaseLost)
    ));
    queue
        .complete(&second.claim)
        .await
        .expect("owner completes");
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn pg_delivery_counter_increments_on_reclaim() {
    let _guard = pg_jobs_lock().await;
    let url = database_url().expect("FORGE_DATABASE_URL");
    let db = PgDatabase::connect(&url).await.expect("connect");
    let queue = PgJobQueue::new(db.clone()).with_lease_secs(1);
    queue.ensure_schema().await.expect("schema");
    reset_job_tables(&db).await;

    queue
        .enqueue(forge_jobs::JobEnvelope::new(
            forge_jobs::TenantScope::Global,
            "pg_delivery",
            json!({}),
        ))
        .await
        .expect("enqueue");
    let first = queue.dequeue().await.expect("dequeue").expect("first");
    assert_eq!(first.deliveries, 1);
    tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
    let second = queue.dequeue().await.expect("dequeue").expect("second");
    assert_eq!(second.deliveries, 2);
    queue.complete(&second.claim).await.expect("complete");
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn pg_enqueue_resets_deliveries() {
    let _guard = pg_jobs_lock().await;
    let url = database_url().expect("FORGE_DATABASE_URL");
    let db = PgDatabase::connect(&url).await.expect("connect");
    let queue = PgJobQueue::new(db.clone()).with_lease_secs(30);
    queue.ensure_schema().await.expect("schema");
    reset_job_tables(&db).await;

    let mut envelope =
        forge_jobs::JobEnvelope::new(forge_jobs::TenantScope::Global, "pg_reset", json!({}));
    envelope.deliveries = 7;
    queue.enqueue(envelope).await.expect("enqueue");
    let claimed = queue.dequeue().await.expect("dequeue").expect("claim");
    assert_eq!(claimed.deliveries, 1);
    queue.complete(&claimed.claim).await.expect("complete");
}
