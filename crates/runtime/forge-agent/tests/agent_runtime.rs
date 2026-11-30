use forge_agent::{
    AgentError, AgentPrincipal, AgentRunner, Checkpointer, MemoryCheckpointer, MemoryTrace,
    PlannedStep, ScriptPlanner, ToolContext, ToolDefinition, ToolFuture, ToolHandler, ToolRegistry,
    TraceEvent,
};
use forge_kernel::core::Cancellation;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

struct EchoTool;

impl ToolHandler for EchoTool {
    fn invoke<'a>(&'a self, ctx: ToolContext<'a>) -> ToolFuture<'a> {
        Box::pin(async move { Ok(ctx.input) })
    }
}

struct SideEffectTool {
    fired: Arc<AtomicBool>,
}

impl ToolHandler for SideEffectTool {
    fn invoke<'a>(&'a self, _ctx: ToolContext<'a>) -> ToolFuture<'a> {
        let fired = self.fired.clone();
        Box::pin(async move {
            fired.store(true, Ordering::SeqCst);
            Ok(json!("ok"))
        })
    }
}

struct SlowTool;

impl ToolHandler for SlowTool {
    fn invoke<'a>(&'a self, ctx: ToolContext<'a>) -> ToolFuture<'a> {
        Box::pin(async move {
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(5)) => Ok(json!("done")),
                _ = ctx.cancel.cancelled() => Err(AgentError::Cancelled),
            }
        })
    }
}

struct CountingFailTool {
    attempts: Arc<AtomicUsize>,
}

impl ToolHandler for CountingFailTool {
    fn invoke<'a>(&'a self, _ctx: ToolContext<'a>) -> ToolFuture<'a> {
        let attempts = self.attempts.clone();
        Box::pin(async move {
            attempts.fetch_add(1, Ordering::SeqCst);
            Err(AgentError::ToolFailed("boom".into()))
        })
    }
}

/// Documents ADR-009 #5: runner has no Transaction type / cross-tool hold.
#[test]
fn runner_api_has_no_transaction_surface() {
    // Compile-time / API shape check: AgentRunner fields are tools/checkpoint/trace only.
    let reg = ToolRegistry::new();
    let cp = Arc::new(MemoryCheckpointer::new());
    let trace = Arc::new(MemoryTrace::new());
    let _runner = AgentRunner::new(reg, cp, trace);
}

#[tokio::test]
async fn parent_cancel_stops_in_flight_step() {
    let mut reg = ToolRegistry::new();
    reg.register(
        ToolDefinition::new("slow", "tools.slow"),
        Arc::new(SlowTool),
    );
    let cp = Arc::new(MemoryCheckpointer::new());
    let trace = Arc::new(MemoryTrace::new());
    let runner = AgentRunner::new(reg, cp, trace.clone());
    let principal = AgentPrincipal::new("u1", ["tools.slow"]);
    let root = Cancellation::new();
    let planner = ScriptPlanner::new(vec![PlannedStep::InvokeTool {
        name: "slow".into(),
        input: json!({}),
    }]);

    let cancel = root.clone();
    let handle = tokio::spawn(async move { runner.run(&principal, &cancel, &planner).await });

    tokio::time::sleep(Duration::from_millis(50)).await;
    root.cancel();
    let err = handle.await.expect("join").expect_err("cancelled");
    assert_eq!(err, AgentError::Cancelled);
    assert!(trace
        .events()
        .iter()
        .any(|e| matches!(e, TraceEvent::Cancelled { .. })));
}

#[tokio::test]
async fn tool_without_permission_does_not_run_side_effect() {
    let fired = Arc::new(AtomicBool::new(false));
    let mut reg = ToolRegistry::new();
    reg.register(
        ToolDefinition::new("explode", "tools.explode"),
        Arc::new(SideEffectTool {
            fired: fired.clone(),
        }),
    );
    let runner = AgentRunner::new(
        reg,
        Arc::new(MemoryCheckpointer::new()),
        Arc::new(MemoryTrace::new()),
    );
    let principal = AgentPrincipal::new("u1", ["tools.other"]);
    let planner = ScriptPlanner::new(vec![PlannedStep::InvokeTool {
        name: "explode".into(),
        input: Value::Null,
    }]);
    let err = runner
        .run(&principal, &Cancellation::new(), &planner)
        .await
        .expect_err("denied");
    assert_eq!(err, AgentError::ToolDenied("tool_permission_denied"));
    assert!(!fired.load(Ordering::SeqCst));
}

#[tokio::test]
async fn wildcard_permission_allows_tool() {
    let mut reg = ToolRegistry::new();
    reg.register(
        ToolDefinition::new("echo", "tools.echo"),
        Arc::new(EchoTool),
    );
    let runner = AgentRunner::new(
        reg,
        Arc::new(MemoryCheckpointer::new()),
        Arc::new(MemoryTrace::new()),
    );
    let principal = AgentPrincipal::new("root", ["*"]);
    let planner = ScriptPlanner::new(vec![PlannedStep::InvokeTool {
        name: "echo".into(),
        input: json!({"ok": true}),
    }]);
    runner
        .run(&principal, &Cancellation::new(), &planner)
        .await
        .expect("wildcard");
}

#[tokio::test]
async fn non_idempotent_failure_is_not_retried() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let mut reg = ToolRegistry::new();
    reg.register(
        ToolDefinition::new("flaky", "tools.flaky").idempotent(false),
        Arc::new(CountingFailTool {
            attempts: attempts.clone(),
        }),
    );
    let runner = AgentRunner::new(
        reg,
        Arc::new(MemoryCheckpointer::new()),
        Arc::new(MemoryTrace::new()),
    );
    let principal = AgentPrincipal::new("u1", ["tools.flaky"]);
    let planner = ScriptPlanner::new(vec![PlannedStep::InvokeTool {
        name: "flaky".into(),
        input: json!({}),
    }]);
    let err = runner
        .run(&principal, &Cancellation::new(), &planner)
        .await
        .expect_err("fail");
    assert!(matches!(err, AgentError::ToolFailed(_)));
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn checkpoint_put_survives_for_resume_seq() {
    let mut reg = ToolRegistry::new();
    reg.register(
        ToolDefinition::new("echo", "tools.echo").idempotent(true),
        Arc::new(EchoTool),
    );
    let cp = Arc::new(MemoryCheckpointer::new());
    let runner = AgentRunner::new(reg, cp.clone(), Arc::new(MemoryTrace::new()));
    let principal = AgentPrincipal::new("u1", ["tools.echo"]);
    let planner = ScriptPlanner::new(vec![
        PlannedStep::InvokeTool {
            name: "echo".into(),
            input: json!({"n": 1}),
        },
        PlannedStep::Done {
            output: json!("finished"),
        },
    ]);
    let result = runner
        .run(&principal, &Cancellation::new(), &planner)
        .await
        .expect("ok");
    assert_eq!(result.output, json!("finished"));
    let saved = cp.get(&result.run_id).expect("cp").expect("present");
    assert_eq!(saved.payload["status"], json!("done"));
    assert!(saved.seq >= 1);
}

#[tokio::test]
async fn resume_does_not_replay_completed_steps() {
    let attempts = Arc::new(AtomicUsize::new(0));

    struct CountEcho {
        attempts: Arc<AtomicUsize>,
    }
    impl ToolHandler for CountEcho {
        fn invoke<'a>(&'a self, ctx: ToolContext<'a>) -> ToolFuture<'a> {
            let attempts = self.attempts.clone();
            Box::pin(async move {
                attempts.fetch_add(1, Ordering::SeqCst);
                Ok(ctx.input)
            })
        }
    }

    let mut reg = ToolRegistry::new();
    reg.register(
        ToolDefinition::new("echo", "tools.echo"),
        Arc::new(CountEcho {
            attempts: attempts.clone(),
        }),
    );
    let runner = AgentRunner::new(
        reg,
        Arc::new(MemoryCheckpointer::new()),
        Arc::new(MemoryTrace::new()),
    );
    let principal = AgentPrincipal::new("u1", ["tools.echo"]);
    // Planner index by seq: seq=1   Done (skip replaying seq=0 tool).
    let planner = ScriptPlanner::new(vec![
        PlannedStep::InvokeTool {
            name: "echo".into(),
            input: json!(0),
        },
        PlannedStep::Done {
            output: json!("resumed"),
        },
    ]);
    let completed = vec![forge_agent::StepRecord {
        seq: 0,
        tool: "echo".into(),
        input: json!(0),
        output: json!(0),
    }];
    let result = runner
        .resume(
            &principal,
            &Cancellation::new(),
            &planner,
            "run-fixed",
            completed,
        )
        .await
        .expect("resume");
    assert_eq!(result.output, json!("resumed"));
    assert_eq!(attempts.load(Ordering::SeqCst), 0);
}
