//! Workflow adapter for durable runs (Plan 5 Task 3).

#![cfg(feature = "agent-run-temporal")]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use forge_kernel::core::{Identity, ModuleContext};
use forge_run::{
    MemoryRunStore, NewRun, RunStatus, RunStep, RunStore, RunWorkflow, StepError, StepOutput,
};
use forge_workflow::MemoryWorkflowEngine;
use serde_json::json;

struct CountingStep {
    name: &'static str,
    hits: AtomicUsize,
}

impl RunStep for CountingStep {
    fn name(&self) -> &'static str {
        self.name
    }

    fn execute<'a>(
        &'a self,
        _ctx: &'a ModuleContext,
        input: serde_json::Value,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<StepOutput, StepError>> + Send + 'a>,
    > {
        Box::pin(async move {
            self.hits.fetch_add(1, Ordering::SeqCst);
            Ok(StepOutput {
                output: json!({"from": self.name, "in": input}),
                next: None,
                artifacts: vec![],
            })
        })
    }
}

#[tokio::test]
async fn two_steps_one_succeeded_retry_does_not_duplicate() {
    let store = Arc::new(MemoryRunStore::new());
    let engine = Arc::new(MemoryWorkflowEngine::new());
    let a = Arc::new(CountingStep {
        name: "fetch",
        hits: AtomicUsize::new(0),
    });
    let b = Arc::new(CountingStep {
        name: "score",
        hits: AtomicUsize::new(0),
    });
    let wf = RunWorkflow::new(store.clone(), engine.clone(), vec![a.clone(), b.clone()]);
    wf.register_definition().unwrap();

    let id = wf
        .start(NewRun {
            kind: "case".into(),
            input: json!({"n": 1}),
            created_by: Identity {
                user_id: Some("u".into()),
                ..Identity::default()
            },
            tenant: None,
            idempotency_key: Some("wf-1".into()),
        })
        .await
        .unwrap();

    wf.drive_to_completion(&id).await.unwrap();
    assert_eq!(store.load(&id).unwrap().status, RunStatus::Succeeded);
    assert_eq!(a.hits.load(Ordering::SeqCst), 1);
    assert_eq!(b.hits.load(Ordering::SeqCst), 1);

    // Idempotent redrive after success: no extra step executions.
    wf.drive_to_completion(&id).await.unwrap();
    assert_eq!(a.hits.load(Ordering::SeqCst), 1);
    assert_eq!(b.hits.load(Ordering::SeqCst), 1);

    // Workflow retry after crash mid-run: restore completed activity keys.
    let store2 = Arc::new(MemoryRunStore::new());
    let engine2 = Arc::new(MemoryWorkflowEngine::new());
    let a2 = Arc::new(CountingStep {
        name: "fetch",
        hits: AtomicUsize::new(0),
    });
    let b2 = Arc::new(CountingStep {
        name: "score",
        hits: AtomicUsize::new(0),
    });
    let wf2 = RunWorkflow::new(store2.clone(), engine2, vec![a2.clone(), b2.clone()]);
    wf2.register_definition().unwrap();
    let id2 = wf2
        .start(NewRun {
            kind: "case".into(),
            input: json!({"n": 2}),
            created_by: Identity::default(),
            tenant: None,
            idempotency_key: None,
        })
        .await
        .unwrap();
    wf2.mark_step_done(&id2.0, "fetch");
    wf2.drive_to_completion(&id2).await.unwrap();
    assert_eq!(a2.hits.load(Ordering::SeqCst), 0);
    assert_eq!(b2.hits.load(Ordering::SeqCst), 1);
    assert_eq!(store2.load(&id2).unwrap().status, RunStatus::Succeeded);
}
