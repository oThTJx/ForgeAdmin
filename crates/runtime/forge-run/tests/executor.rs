//! Local runner checkpointed retries (Plan 5 Task 2).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use forge_kernel::core::{Identity, ModuleContext};
use forge_run::{
    step_idempotency_key, LocalRunner, MemoryRunStore, NewRun, RunStatus, RunStep, RunStore,
    StepError, StepOutput,
};
use serde_json::json;

struct FlakyThenOk {
    hits: AtomicUsize,
}

impl RunStep for FlakyThenOk {
    fn name(&self) -> &'static str {
        "analyze"
    }

    fn execute<'a>(
        &'a self,
        _ctx: &'a ModuleContext,
        input: serde_json::Value,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<StepOutput, StepError>> + Send + 'a>,
    > {
        Box::pin(async move {
            let n = self.hits.fetch_add(1, Ordering::SeqCst) + 1;
            if n < 3 {
                return Err(StepError::Transient(format!("fail-{n}")));
            }
            Ok(StepOutput {
                output: json!({"analyzed": input, "attempts": n}),
                next: None,
                artifacts: vec![],
            })
        })
    }
}

struct OnceStep {
    name: &'static str,
    hits: AtomicUsize,
}

impl RunStep for OnceStep {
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
                output: input,
                next: None,
                artifacts: vec![],
            })
        })
    }
}

#[tokio::test]
async fn flaky_step_retries_three_times_then_succeeds() {
    let store = Arc::new(MemoryRunStore::new());
    let step = Arc::new(FlakyThenOk {
        hits: AtomicUsize::new(0),
    });
    let runner = LocalRunner::new(store.clone(), vec![step.clone()]);
    let id = runner
        .create(NewRun {
            kind: "case".into(),
            input: json!({"x": 1}),
            created_by: Identity {
                user_id: Some("ops".into()),
                ..Identity::default()
            },
            tenant: None,
            idempotency_key: None,
        })
        .unwrap();

    let run = runner.run(&id).await.expect("run");
    assert_eq!(run.status, RunStatus::Succeeded);
    assert_eq!(step.hits.load(Ordering::SeqCst), 3);
    assert_eq!(
        step_idempotency_key(&id.0, "analyze", 2),
        format!("run:{}:step:analyze:2", id.0)
    );
}

#[tokio::test]
async fn completed_steps_skip_after_restart() {
    let store = Arc::new(MemoryRunStore::new());
    let a = Arc::new(OnceStep {
        name: "a",
        hits: AtomicUsize::new(0),
    });
    let b = Arc::new(OnceStep {
        name: "b",
        hits: AtomicUsize::new(0),
    });
    let runner = LocalRunner::new(store.clone(), vec![a.clone(), b.clone()]);
    let id = runner
        .create(NewRun {
            kind: "batch".into(),
            input: json!({}),
            created_by: Identity::default(),
            tenant: None,
            idempotency_key: Some("once".into()),
        })
        .unwrap();

    // First attempt: complete only step a via checkpoint restore simulation.
    store
        .transition(&id, RunStatus::Pending, RunStatus::Running)
        .unwrap();
    store
        .checkpoint(&id, 1, json!({"step": "a"}))
        .unwrap();

    let runner2 = LocalRunner::new(store.clone(), vec![a.clone(), b.clone()]);
    runner2.restore_completed(["a".into()]);
    let run = runner2.run(&id).await.expect("resume");
    assert_eq!(run.status, RunStatus::Succeeded);
    assert_eq!(a.hits.load(Ordering::SeqCst), 0, "a must not re-run");
    assert_eq!(b.hits.load(Ordering::SeqCst), 1);
}
