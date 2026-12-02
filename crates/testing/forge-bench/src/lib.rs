//! Shared fixtures and regression thresholds for Plan 06 baselines.
//!
//! CI compiles benches (`cargo bench -p forge-bench --no-run`) and runs
//! reliability tests. Absolute timings live in
//! `docs/superpowers/baselines/2026-12-01-platform-performance.md` and are
//! machine-dependent; gates fail on large functional regressions only.

use forge_admin_runtime::{
    notes_resource, AdminPrincipal, AdminRuntime, MemoryNotesStore, PermissionPolicy, UserQuery,
};
use forge_contracts::jobs::{EnqueueOptions, EnqueueResult};
use forge_jobs::{JobEnvelope, JobQueue, MemoryJobQueue};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

/// Default synthetic list size for local benches (not the 1M load profile).
pub const BENCH_LIST_ROWS: usize = 10_000;

/// Load-profile row count documented for full runs (`scripts/load-admin.sh`).
pub const LOAD_LIST_ROWS: usize = 1_000_000;

/// Soft ceiling: Admin list p95 over BENCH_LIST_ROWS on a warm debug build.
pub const ADMIN_LIST_P95_MS_SOFT: u64 = 2_500;

/// Soft ceiling: unique enqueue contention round-trip.
pub const UNIQUE_ENQUEUE_P95_MS_SOFT: u64 = 50;

/// Soft ceiling: AgentRunState serialize+resume round-trip.
pub const AGENT_RESUME_P95_MS_SOFT: u64 = 25;

pub fn notes_principal() -> AdminPrincipal {
    AdminPrincipal::new(
        "bench",
        [
            "notes.access",
            "notes.create",
            "notes.update",
            "notes.delete",
            "notes.field.internal_score",
        ],
    )
}

pub fn seeded_notes_runtime(rows: usize) -> (AdminRuntime<PermissionPolicy>, Arc<MemoryNotesStore>) {
    let store = Arc::new(MemoryNotesStore::new());
    for i in 0..rows {
        store.insert(
            format!("n{i}"),
            "bench",
            format!("note-{i}"),
            i % 2 == 0,
        );
    }
    let mut runtime = AdminRuntime::new(PermissionPolicy::new());
    runtime
        .register(notes_resource(), store.clone())
        .expect("register notes");
    (runtime, store)
}

pub async fn list_notes_page(
    runtime: &AdminRuntime<PermissionPolicy>,
    principal: &AdminPrincipal,
    page_size: u32,
) -> usize {
    let mut query = UserQuery::new("notes");
    query.limit = Some(u64::from(page_size));
    query.offset = Some(0);
    let page = runtime.list(principal, query).await.expect("list");
    page.items.len()
}

pub async fn enqueue_unique_contention(workers: usize) -> (usize, usize) {
    let queue = Arc::new(MemoryJobQueue::new().with_lease(Duration::from_secs(30)));
    let mut handles = Vec::new();
    for i in 0..workers {
        let q = queue.clone();
        handles.push(tokio::spawn(async move {
            let envelope = JobEnvelope::new("bench.job", json!({ "i": i }));
            q.enqueue_with(
                envelope,
                EnqueueOptions::new().unique_key("bench-unique"),
            )
            .await
            .expect("enqueue")
        }));
    }
    let mut enqueued = 0usize;
    let mut pending = 0usize;
    for h in handles {
        match h.await.expect("join") {
            EnqueueResult::Enqueued { .. } => enqueued += 1,
            EnqueueResult::AlreadyPending { .. } => pending += 1,
        }
    }
    (enqueued, pending)
}

pub async fn claim_all(queue: &MemoryJobQueue) -> usize {
    let mut n = 0usize;
    while queue.dequeue().await.expect("dequeue").is_some() {
        n += 1;
    }
    n
}
