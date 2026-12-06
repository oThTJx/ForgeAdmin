use forge_jobs::{
    JobDefinition, JobHandler, JobInvokeContext, JobOutcome, JobPrincipal, JobRegistry, JobResult,
    JobWorker, MemoryJobQueue,
};
use forge_obs::TraceContext;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[test]
fn invalid_traceparent_creates_root_trace() {
    let headers: BTreeMap<String, String> =
        BTreeMap::from([("traceparent".into(), "not-a-valid-header".into())]);
    let ctx = TraceContext::from_headers(headers.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    assert_eq!(ctx.trace_id.len(), 32);
    assert_eq!(ctx.span_id.len(), 16);
    assert!(ctx.traceparent.starts_with("00-"));
}

#[test]
fn valid_traceparent_is_preserved() {
    let parent =
        TraceContext::from_parts("4bf92f3577b34da6a3ce929d0e0e4736", "00f067aa0ba902b7", true);
    let mut headers = BTreeMap::new();
    parent.inject_headers(&mut headers);
    let restored =
        TraceContext::from_headers(headers.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    assert_eq!(restored.trace_id, parent.trace_id);
    assert_eq!(restored.span_id, parent.span_id);
    assert!(restored.sampled);
}

#[tokio::test]
async fn http_to_job_to_worker_preserves_trace_id() {
    let http_ctx =
        TraceContext::from_parts("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "bbbbbbbbbbbbbbbb", true);
    let mut outgoing = BTreeMap::<String, String>::new();
    http_ctx.inject_headers(&mut outgoing);

    let enqueued_ctx =
        TraceContext::from_headers(outgoing.iter().map(|(k, v)| (k.as_str(), v.as_str())));

    let seen = Arc::new(Mutex::new(None));
    struct CaptureTrace {
        seen: Arc<Mutex<Option<String>>>,
    }
    impl JobHandler for CaptureTrace {
        fn invoke<'a>(
            &'a self,
            ctx: JobInvokeContext<'a>,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = JobResult<serde_json::Value>> + Send + 'a>,
        > {
            let seen = self.seen.clone();
            Box::pin(async move {
                *seen.lock().expect("poison") = Some(ctx.job.execution.trace_id.0.clone());
                Ok(json!({ "ok": true }))
            })
        }
    }

    let mut registry = JobRegistry::new();
    registry
        .register(
            JobDefinition::new("demo").permission("jobs.demo"),
            Arc::new(CaptureTrace { seen: seen.clone() }),
        )
        .expect("register demo");
    let queue = Arc::new(MemoryJobQueue::new());
    let worker = JobWorker::new(registry, queue);
    let principal = JobPrincipal::new("alice", ["jobs.demo"]);

    worker
        .enqueue_traced(
            &principal,
            "demo",
            json!({ "n": 1 }),
            Some(enqueued_ctx.clone()),
        )
        .await
        .expect("enqueue");

    let outcome = worker.run_once(&principal).await.expect("worker ran");
    assert!(matches!(outcome, JobOutcome::Succeeded));
    let restored = seen.lock().expect("poison").clone().expect("trace seen");
    assert_eq!(restored, http_ctx.trace_id);
    assert_eq!(restored, enqueued_ctx.trace_id);
}
