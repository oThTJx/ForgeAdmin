use criterion::{criterion_group, criterion_main, Criterion};
use forge_bench::{claim_all, enqueue_unique_contention};
use forge_contracts::jobs::EnqueueOptions;
use forge_jobs::{JobEnvelope, JobQueue, MemoryJobQueue};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;
use tokio::runtime::Runtime;

fn job_claim_throughput(c: &mut Criterion) {
    let rt = Runtime::new().expect("rt");
    let mut group = c.benchmark_group("jobs_claim");
    group.sample_size(10);
    group.bench_function("enqueue_dequeue_1k", |b| {
        b.iter(|| {
            rt.block_on(async {
                let queue = MemoryJobQueue::new().with_lease(Duration::from_secs(5));
                for i in 0..1_000 {
                    queue
                        .enqueue(JobEnvelope::new(
                            forge_jobs::TenantScope::Global,
                            "bench.job",
                            json!({ "i": i }),
                        ))
                        .await
                        .expect("enqueue");
                }
                claim_all(&queue).await
            })
        });
    });
    group.finish();
}

fn unique_enqueue_contention(c: &mut Criterion) {
    let rt = Runtime::new().expect("rt");
    let mut group = c.benchmark_group("jobs_unique");
    group.sample_size(10);
    group.bench_function("unique_key_32_workers", |b| {
        b.iter(|| rt.block_on(enqueue_unique_contention(32)));
    });
    group.bench_function("priority_order", |b| {
        b.iter(|| {
            rt.block_on(async {
                let queue = Arc::new(MemoryJobQueue::new().with_lease(Duration::from_secs(5)));
                queue
                    .enqueue_with(
                        JobEnvelope::new(forge_jobs::TenantScope::Global, "low", json!({})),
                        EnqueueOptions::new().priority(-10),
                    )
                    .await
                    .unwrap();
                queue
                    .enqueue_with(
                        JobEnvelope::new(forge_jobs::TenantScope::Global, "high", json!({})),
                        EnqueueOptions::new().priority(100),
                    )
                    .await
                    .unwrap();
                let first = queue.dequeue().await.unwrap().unwrap();
                assert_eq!(first.envelope.name, "high");
                // drain remaining so next iteration starts clean
                let _ = queue.dequeue().await;
                first.envelope.name
            })
        });
    });
    group.finish();
}

criterion_group!(benches, job_claim_throughput, unique_enqueue_contention);
criterion_main!(benches);
