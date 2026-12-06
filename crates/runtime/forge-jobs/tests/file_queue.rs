use forge_jobs::{
    FileJobQueue, JobDefinition, JobFuture, JobHandler, JobInvokeContext, JobOutcome, JobPrincipal,
    JobQueue, JobRegistry, JobWorker,
};
use serde_json::json;
use std::sync::Arc;

struct OkJob;

impl JobHandler for OkJob {
    fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move { Ok(ctx.payload) })
    }
}

#[tokio::test]
async fn file_queue_survives_reopen() {
    let dir = std::env::temp_dir().join(format!("forge-jobs-{}", uuid::Uuid::new_v4()));
    let path = dir.join("queue.json");

    {
        let queue = Arc::new(FileJobQueue::open(&path).unwrap());
        let mut reg = JobRegistry::new();
        reg.register(JobDefinition::new("ok"), Arc::new(OkJob))
            .expect("register");
        let worker = JobWorker::new(reg, queue.clone());
        let principal = JobPrincipal::anonymous();
        worker
            .enqueue(&principal, "ok", json!({"n": 1}))
            .await
            .unwrap();
        assert_eq!(queue.len().await.unwrap(), 1);
    }

    let queue = Arc::new(FileJobQueue::open(&path).unwrap());
    assert_eq!(queue.len().await.unwrap(), 1);
    let mut reg = JobRegistry::new();
    reg.register(JobDefinition::new("ok"), Arc::new(OkJob))
        .expect("register");
    let worker = JobWorker::new(reg, queue);
    let principal = JobPrincipal::anonymous();
    let outcomes = worker.drain(&principal).await;
    assert_eq!(outcomes, vec![JobOutcome::Succeeded]);

    let _ = std::fs::remove_dir_all(dir);
}
