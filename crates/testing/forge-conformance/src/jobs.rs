//! Job queue conformance (unique key + priority ordering).

use crate::ConformanceReport;
use forge_jobs::{EnqueueOptions, EnqueueResult, JobEnvelope, JobQueue, MemoryJobQueue};
use serde_json::json;

/// Run uniqueness + priority checks against a provided [`JobQueue`].
pub async fn run_job_conformance(
    adapter_name: &str,
    queue: Box<dyn JobQueue>,
) -> ConformanceReport {
    let mut report = ConformanceReport::new("jobs", adapter_name);

    let first = queue
        .enqueue_with(
            JobEnvelope::new(forge_jobs::TenantScope::Global, "demo", json!({"n": 1})),
            EnqueueOptions::new().unique_key("forge-conformance:unique"),
        )
        .await;
    let first_ok = first.as_ref().map(|r| r.is_enqueued()).unwrap_or(false);
    report.check("unique_enqueue", first_ok, format!("{first:?}"));
    let first_id = first.ok().map(|r| r.job_id().to_string());

    let second = queue
        .enqueue_with(
            JobEnvelope::new(forge_jobs::TenantScope::Global, "demo", json!({"n": 2})),
            EnqueueOptions::new().unique_key("forge-conformance:unique"),
        )
        .await;
    let unique_ok = matches!(
        second,
        Ok(EnqueueResult::AlreadyPending { ref job_id })
            if first_id.as_ref().is_some_and(|id| id == job_id)
    );
    report.check("unique_dedupe", unique_ok, format!("{second:?}"));

    // Complete the unique job so priority jobs are the only remaining work.
    if let Ok(Some(job)) = queue.dequeue().await {
        let _ = queue.complete(&job.claim).await;
    }

    let _ = queue
        .enqueue_with(
            JobEnvelope::new(forge_jobs::TenantScope::Global, "low", json!({})),
            EnqueueOptions::new().priority(1),
        )
        .await;
    let _ = queue
        .enqueue_with(
            JobEnvelope::new(forge_jobs::TenantScope::Global, "high", json!({})),
            EnqueueOptions::new().priority(10),
        )
        .await;

    let mut seen_high_before_low = false;
    let mut saw_high = false;
    let mut saw_low = false;
    for _ in 0..8 {
        let Some(job) = queue.dequeue().await.ok().flatten() else {
            break;
        };
        if job.envelope.name == "high" {
            saw_high = true;
            if !saw_low {
                seen_high_before_low = true;
            }
        }
        if job.envelope.name == "low" {
            saw_low = true;
        }
        let _ = queue.complete(&job.claim).await;
    }
    report.check(
        "priority_order",
        saw_high && saw_low && seen_high_before_low,
        format!("high={saw_high} low={saw_low} high_first={seen_high_before_low}"),
    );

    report
}

/// Convenience factory for the in-memory queue.
pub fn memory_job_queue() -> Box<dyn JobQueue> {
    Box::new(MemoryJobQueue::new())
}
