//! Jobs CLI sample (ADR-011 / ADR-017 / ADR-018): Worker without Web / Admin / Agent.
//!
//! Queue selection:
//! - `FORGE_DATABASE_URL=...` + `--features postgres` → PgJobQueue（多进程）
//! - `FORGE_JOBS_FILE=path` → FileJobQueue（单进程；lease/自动续租/退避/死信/重启恢复）
//! - else → memory（仅本地演示）

use forge_jobs::{
    FileJobQueue, FnJobActorValidator, JobActor, JobActorValidator, JobDefinition, JobError,
    JobFuture, JobHandler, JobInvokeContext, JobOutcome, JobPrincipal, JobQueue, JobRegistry,
    JobWorker, MemoryJobQueue,
};
use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// Demo live check: production should resolve the user from the identity store
/// and compare `perm_version` / status, not a local counter.
fn live_validator(version: Arc<AtomicU64>) -> Arc<dyn JobActorValidator> {
    Arc::new(FnJobActorValidator::new({
        let version = version.clone();
        move |actor: &JobActor| {
            let version = version.clone();
            let user = actor.user_id.clone();
            let snapshot = actor.perm_version;
            async move {
                if user.as_deref() != Some("cli-user") {
                    return Err(JobError::Denied("unknown_actor"));
                }
                if snapshot != version.load(Ordering::SeqCst) {
                    return Err(JobError::Denied("actor_stale"));
                }
                Ok(())
            }
        }
    }))
}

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
    let live_version = Arc::new(AtomicU64::new(1));
    let worker = JobWorker::new(registry, queue).with_actor_validator(live_validator(live_version));
    let mut principal = JobPrincipal::new("cli-user", ["jobs.print"]);
    principal.identity.perm_version = 1;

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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn validator_rejects_stale_actor_snapshot() {
        let live = Arc::new(AtomicU64::new(2));
        let validator = live_validator(live);

        let stale = JobActor {
            user_id: Some("cli-user".into()),
            perm_version: 1,
            ..Default::default()
        };
        assert_eq!(
            validator.validate(&stale).await.unwrap_err(),
            JobError::Denied("actor_stale")
        );

        let current = JobActor {
            perm_version: 2,
            ..stale.clone()
        };
        validator.validate(&current).await.expect("current actor");

        let other = JobActor {
            user_id: Some("someone-else".into()),
            perm_version: 2,
            ..Default::default()
        };
        assert_eq!(
            validator.validate(&other).await.unwrap_err(),
            JobError::Denied("unknown_actor")
        );
    }
}
