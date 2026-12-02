//! Worker service template — jobs queue only, no HTTP listener.

use forge_jobs::{JobEnvelope, JobQueue, MemoryJobQueue};
use serde_json::json;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let queue = MemoryJobQueue::new();
    queue
        .enqueue(JobEnvelope::new("demo.echo", json!({ "msg": "worker-service" })))
        .await?;
    let job = queue.dequeue().await?.expect("one job");
    println!("worker claimed {}", job.id);
    // Queue worker only — smoke scripts assert there is no HTTP listener.
    Ok(())
}
