use forge_bench::{claim_all, enqueue_unique_contention, notes_principal, seeded_notes_runtime};
use forge_contracts::jobs::{EnqueueOptions, EnqueueResult};
use forge_jobs::{JobEnvelope, JobQueue, MemoryJobQueue};
use serde_json::json;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

#[tokio::test]
async fn unique_enqueue_never_duplicates_under_contention() {
    for _ in 0..8 {
        let (enqueued, pending) = enqueue_unique_contention(64).await;
        assert_eq!(enqueued, 1, "exactly one unique job must win");
        assert_eq!(pending, 63, "remaining workers see AlreadyPending");
    }
}

#[tokio::test]
async fn concurrent_claims_do_not_duplicate_job_ids() {
    let queue = Arc::new(MemoryJobQueue::new().with_lease(Duration::from_secs(30)));
    for i in 0..200 {
        queue
            .enqueue(JobEnvelope::new(
                forge_jobs::TenantScope::Global,
                "bench.job",
                json!({ "i": i }),
            ))
            .await
            .unwrap();
    }

    let mut handles = Vec::new();
    for _ in 0..8 {
        let q = queue.clone();
        handles.push(tokio::spawn(async move {
            let mut ids = Vec::new();
            while let Some(job) = q.dequeue().await.unwrap() {
                ids.push(job.envelope.id);
            }
            ids
        }));
    }

    let mut all = BTreeSet::new();
    let mut total = 0usize;
    for h in handles {
        for id in h.await.unwrap() {
            assert!(all.insert(id.clone()), "duplicate claim for {id}");
            total += 1;
        }
    }
    assert_eq!(total, 200);
    assert_eq!(claim_all(&queue).await, 0);
}

#[tokio::test]
async fn delayed_jobs_are_not_claimed_early() {
    let queue = MemoryJobQueue::new().with_lease(Duration::from_secs(5));
    let future = std::time::SystemTime::now() + Duration::from_secs(60);
    queue
        .enqueue_with(
            JobEnvelope::new(forge_jobs::TenantScope::Global, "delayed", json!({})),
            EnqueueOptions::new().available_at(future),
        )
        .await
        .unwrap();
    assert!(queue.dequeue().await.unwrap().is_none());
}

#[tokio::test]
async fn admin_list_survives_concurrent_readers() {
    let (runtime, _store) = seeded_notes_runtime(2_000);
    let runtime = Arc::new(runtime);
    let principal = Arc::new(notes_principal());
    let mut handles = Vec::new();
    for _ in 0..8 {
        let rt = runtime.clone();
        let p = principal.clone();
        handles.push(tokio::spawn(async move {
            forge_bench::list_notes_page(&rt, &p, 50).await
        }));
    }
    for h in handles {
        assert_eq!(h.await.unwrap(), 50);
    }
}

#[tokio::test]
async fn unique_then_claim_exactly_once() {
    let queue = Arc::new(MemoryJobQueue::new().with_lease(Duration::from_secs(30)));
    let mut handles = Vec::new();
    for i in 0..32 {
        let q = queue.clone();
        handles.push(tokio::spawn(async move {
            q.enqueue_with(
                JobEnvelope::new(forge_jobs::TenantScope::Global, "once", json!({ "i": i })),
                EnqueueOptions::new().unique_key("once-key"),
            )
            .await
            .unwrap()
        }));
    }
    let mut winners = 0usize;
    for h in handles {
        if matches!(h.await.unwrap(), EnqueueResult::Enqueued { .. }) {
            winners += 1;
        }
    }
    assert_eq!(winners, 1);
    assert_eq!(claim_all(&queue).await, 1);
    assert_eq!(claim_all(&queue).await, 0);
}
