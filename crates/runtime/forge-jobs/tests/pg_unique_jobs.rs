//! Ignored by default. Run with:
//! `FORGE_DATABASE_URL=postgres://... cargo test -p forge-jobs --features postgres --test pg_unique_jobs -- --ignored`

#![cfg(feature = "postgres")]

use forge_data_postgres::PgDatabase;
use forge_jobs::{EnqueueOptions, EnqueueResult, JobEnvelope, JobQueue, PgJobQueue};
use serde_json::json;
use std::time::{Duration, SystemTime};

fn database_url() -> Option<String> {
    std::env::var("FORGE_DATABASE_URL")
        .ok()
        .filter(|s| !s.is_empty())
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn pg_unique_pending_dedupes() {
    let url = database_url().expect("FORGE_DATABASE_URL");
    let db = PgDatabase::connect(&url).await.expect("connect");
    let queue = PgJobQueue::new(db).with_lease_secs(30);
    queue.ensure_schema().await.expect("schema");

    let key = format!("pg-unique-{}", uuid::Uuid::new_v4());
    let first = queue
        .enqueue_with(
            JobEnvelope::new("demo", json!({"n": 1})),
            EnqueueOptions::new().unique_key(key.clone()),
        )
        .await
        .unwrap();
    assert!(first.is_enqueued());

    let second = queue
        .enqueue_with(
            JobEnvelope::new("demo", json!({"n": 2})),
            EnqueueOptions::new().unique_key(key),
        )
        .await
        .unwrap();
    match second {
        EnqueueResult::AlreadyPending { job_id } => assert_eq!(job_id, first.job_id()),
        other => panic!("expected AlreadyPending, got {other:?}"),
    }
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn pg_priority_and_delay() {
    let url = database_url().expect("FORGE_DATABASE_URL");
    let db = PgDatabase::connect(&url).await.expect("connect");
    let queue = PgJobQueue::new(db).with_lease_secs(30);
    queue.ensure_schema().await.expect("schema");

    let later = SystemTime::now() + Duration::from_secs(3600);
    queue
        .enqueue_with(
            JobEnvelope::new(
                "demo",
                json!({"when": "later", "tag": uuid::Uuid::new_v4().to_string()}),
            ),
            EnqueueOptions::new().available_at(later).priority(100),
        )
        .await
        .unwrap();
    let tag = uuid::Uuid::new_v4().to_string();
    queue
        .enqueue_with(
            JobEnvelope::new("demo", json!({"when": "now", "tag": tag.clone()})),
            EnqueueOptions::new().priority(1),
        )
        .await
        .unwrap();

    // Drain until we see our tagged "now" job (table may have leftovers from other tests).
    let mut found = false;
    for _ in 0..50 {
        let Some(job) = queue.dequeue().await.unwrap() else {
            break;
        };
        if job.payload.get("tag").and_then(|v| v.as_str()) == Some(tag.as_str()) {
            assert_eq!(job.payload["when"], json!("now"));
            found = true;
            queue.complete(&job.id).await.unwrap();
            break;
        }
        queue.complete(&job.id).await.unwrap();
    }
    assert!(found, "expected to claim the available low-priority job");
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn pg_plain_enqueue_honors_envelope_key_and_priority() {
    let url = database_url().expect("FORGE_DATABASE_URL");
    let db = PgDatabase::connect(&url).await.expect("connect");
    let queue = PgJobQueue::new(db).with_lease_secs(30);
    queue.ensure_schema().await.expect("schema");

    let key = format!("pg-envelope-{}", uuid::Uuid::new_v4());
    let job_name = format!("pg_envelope_{}", uuid::Uuid::new_v4());
    let mut first = JobEnvelope::new(job_name.clone(), json!({"n": 1}));
    first.unique_key = Some(key.clone());
    first.priority = 1_000_000;
    queue.enqueue(first).await.unwrap();

    let mut second = JobEnvelope::new(job_name.clone(), json!({"n": 2}));
    second.unique_key = Some(key);
    second.priority = 1_000_001;
    queue.enqueue(second).await.unwrap();

    let claimed = queue.dequeue().await.unwrap().expect("claim");
    assert_eq!(claimed.name, job_name);
    assert_eq!(
        claimed.priority, 1_000_000,
        "plain enqueue must preserve envelope priority"
    );
    assert!(
        queue.dequeue().await.unwrap().is_none(),
        "envelope unique_key must dedupe the second plain enqueue"
    );
    queue.complete(&claimed.id).await.unwrap();
}
