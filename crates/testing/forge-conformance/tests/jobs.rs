use forge_conformance::{run_job_conformance, ConformanceReport};
use forge_jobs::MemoryJobQueue;

#[tokio::test]
async fn memory_job_queue_conformance() {
    let report: ConformanceReport =
        run_job_conformance("memory", Box::new(MemoryJobQueue::new())).await;
    report.assert_passed();
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn postgres_job_queue_conformance() {
    // Placeholder: PG suite stays ignored without a disposable database URL.
    // Hosts wire `PgJobQueue` the same way as memory once the URL is set.
    let _ = std::env::var("FORGE_DATABASE_URL").expect("FORGE_DATABASE_URL");
}
