//! Jobs CLI sample (ADR-011 / ADR-017 / ADR-018): Worker without Web / Admin / Agent.
//!
//! Queue selection (durable **default for production** = Postgres):
//! - `FORGE_DATABASE_URL=...` + `--features postgres` → PgJobQueue（推荐）
//! - `FORGE_JOBS_FILE=path` → FileJobQueue
//! - else → memory（仅本地演示）

use forge_jobs::{
    FileJobQueue, JobDefinition, JobFuture, JobHandler, JobInvokeContext, JobOutcome, JobPrincipal,
    JobQueue, JobRegistry, JobWorker, MemoryJobQueue,
};
use serde_json::json;
use std::sync::Arc;

struct PrintJob;

impl JobHandler for PrintJob {
    fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move {
            let msg = ctx
                .payload
                .get("msg")
                .and_then(|v| v.as_str())
                .unwrap_or("(empty)");
            println!(
                "job_id={} attempt={} msg={msg}",
                ctx.job.job_id, ctx.job.attempt
            );
            Ok(json!({ "echo": msg }))
        })
    }
}

async fn open_queue() -> Result<Arc<dyn JobQueue>, Box<dyn std::error::Error>> {
    #[cfg(feature = "postgres")]
    if let Ok(url) = std::env::var("FORGE_DATABASE_URL") {
        use forge_data_postgres::PgDatabase;
        use forge_jobs::PgJobQueue;
        println!("jobs-cli queue: postgres");
        let db = PgDatabase::connect(&url).await?;
        let queue = PgJobQueue::new(db);
        queue.ensure_schema().await?;
        return Ok(Arc::new(queue));
    }

    if let Ok(path) = std::env::var("FORGE_JOBS_FILE") {
        println!("jobs-cli queue: file ({path})");
        return Ok(Arc::new(FileJobQueue::open(path)?));
    }

    println!("jobs-cli queue: memory");
    Ok(Arc::new(MemoryJobQueue::new()))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut registry = JobRegistry::new();
    registry.register(
        JobDefinition::new("print")
            .permission("jobs.print")
            .max_attempts(2)
            .retryable(false),
        Arc::new(PrintJob),
    );

    let queue = open_queue().await?;
    let worker = JobWorker::new(registry, queue);
    let principal = JobPrincipal::new("cli-user", ["jobs.print"]);

    worker
        .enqueue(&principal, "print", json!({ "msg": "hello-jobs" }))
        .await?;
    worker
        .enqueue(&principal, "print", json!({ "msg": "second" }))
        .await?;

    let outcomes = worker.drain(&principal).await;
    assert_eq!(outcomes, vec![JobOutcome::Succeeded, JobOutcome::Succeeded]);
    println!("drained {} job(s)", outcomes.len());
    Ok(())
}
