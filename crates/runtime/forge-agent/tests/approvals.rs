use forge_agent::{
    recover_after_crash, schema_for, AgentMessage, AgentPrincipal, AgentRunState, AgentStep,
    ApprovalExecutor, CountingTool, ModelResponse, PendingToolCall, TokenUsage, ToolApproval,
    ToolApprovalDecision, ToolDefinition, ToolExecutionStatus, ToolRegistry,
};
use forge_kernel::core::Cancellation;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn call(requires_approval: bool, hash: &str) -> PendingToolCall {
    PendingToolCall {
        id: "c1".into(),
        name: "transfer".into(),
        arguments: json!({"amount": 1}),
        schema_hash: hash.into(),
        requires_approval,
    }
}

#[tokio::test]
async fn tool_requiring_approval_pauses() {
    let state = {
        let mut s = AgentRunState::new("r", "c", "pay", vec![schema_for("transfer", "h1")]);
        s.apply_model_response(ModelResponse {
            message: AgentMessage::assistant("tool"),
            tool_calls: vec![call(true, "h1")],
            usage: TokenUsage::default(),
            raw: None,
        })
        .unwrap();
        s
    };
    assert!(matches!(state.next_step(), AgentStep::AwaitApproval { .. }));
}

#[tokio::test]
async fn approve_once_can_continue() {
    let hits = Arc::new(AtomicUsize::new(0));
    let mut reg = ToolRegistry::new();
    reg.register(
        ToolDefinition::new("transfer", "tools.transfer").idempotent(true),
        Arc::new(CountingTool {
            hits: hits.clone(),
        }),
    );
    let exec = ApprovalExecutor::new(reg);
    let mut state = AgentRunState::new("r", "c", "pay", vec![schema_for("transfer", "h1")]);
    state
        .apply_model_response(ModelResponse {
            message: AgentMessage::assistant("tool"),
            tool_calls: vec![call(true, "h1")],
            usage: TokenUsage::default(),
            raw: None,
        })
        .unwrap();

    ApprovalExecutor::decide(
        &mut state,
        ToolApproval {
            tool_call_id: "c1".into(),
            decision: ToolApprovalDecision::Approve,
            reason: None,
        },
    )
    .unwrap();
    assert!(matches!(state.next_step(), AgentStep::CallTools { .. }));

    let principal = AgentPrincipal::new("alice", ["tools.transfer"]);
    exec.drain_tools(&mut state, &principal, &Cancellation::new())
        .await
        .unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert!(matches!(state.next_step(), AgentStep::CallModel { .. }));
}

#[tokio::test]
async fn reject_yields_tool_result_without_execution() {
    let hits = Arc::new(AtomicUsize::new(0));
    let mut reg = ToolRegistry::new();
    reg.register(
        ToolDefinition::new("transfer", "tools.transfer"),
        Arc::new(CountingTool {
            hits: hits.clone(),
        }),
    );
    let exec = ApprovalExecutor::new(reg);
    let mut state = AgentRunState::new("r", "c", "pay", vec![schema_for("transfer", "h1")]);
    state
        .apply_model_response(ModelResponse {
            message: AgentMessage::assistant("tool"),
            tool_calls: vec![call(true, "h1")],
            usage: TokenUsage::default(),
            raw: None,
        })
        .unwrap();
    ApprovalExecutor::decide(
        &mut state,
        ToolApproval {
            tool_call_id: "c1".into(),
            decision: ToolApprovalDecision::Reject,
            reason: Some("no".into()),
        },
    )
    .unwrap();
    let principal = AgentPrincipal::new("alice", ["tools.transfer"]);
    let results = exec
        .drain_tools(&mut state, &principal, &Cancellation::new())
        .await
        .unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    assert!(results[0].1.contains("denied"));
}

#[tokio::test]
async fn checkpointed_success_skips_reexecution() {
    let hits = Arc::new(AtomicUsize::new(0));
    let mut reg = ToolRegistry::new();
    reg.register(
        ToolDefinition::new("transfer", "tools.transfer").idempotent(true),
        Arc::new(CountingTool {
            hits: hits.clone(),
        }),
    );
    let exec = ApprovalExecutor::new(reg);
    let mut state = AgentRunState::new("r", "c", "pay", vec![schema_for("transfer", "h1")]);
    state
        .apply_model_response(ModelResponse {
            message: AgentMessage::assistant("tool"),
            tool_calls: vec![call(false, "h1")],
            usage: TokenUsage::default(),
            raw: None,
        })
        .unwrap();
    let principal = AgentPrincipal::new("alice", ["tools.transfer"]);
    exec.drain_tools(&mut state, &principal, &Cancellation::new())
        .await
        .unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // Simulate resume: rewind to awaiting tools with Succeeded ledger.
    let mut resumed = AgentRunState::new("r", "c", "pay", vec![schema_for("transfer", "h1")]);
    resumed
        .apply_model_response(ModelResponse {
            message: AgentMessage::assistant("tool"),
            tool_calls: vec![call(false, "h1")],
            usage: TokenUsage::default(),
            raw: None,
        })
        .unwrap();
    resumed.tool_execution_ledger = state.tool_execution_ledger.clone();
    assert_eq!(
        resumed.tool_execution_ledger.get("c1").unwrap().status,
        ToolExecutionStatus::Succeeded
    );
    exec.drain_tools(&mut resumed, &principal, &Cancellation::new())
        .await
        .unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 1, "must not execute again");
}

#[tokio::test]
async fn inflight_after_crash_becomes_unknown() {
    let hits = Arc::new(AtomicUsize::new(0));
    let mut reg = ToolRegistry::new();
    reg.register(
        ToolDefinition::new("transfer", "tools.transfer"), // non-idempotent
        Arc::new(CountingTool {
            hits: hits.clone(),
        }),
    );
    let exec = ApprovalExecutor::new(reg);
    let mut state = AgentRunState::new("r", "c", "pay", vec![schema_for("transfer", "h1")]);
    state
        .apply_model_response(ModelResponse {
            message: AgentMessage::assistant("tool"),
            tool_calls: vec![call(false, "h1")],
            usage: TokenUsage::default(),
            raw: None,
        })
        .unwrap();
    state.tool_execution_ledger.mark_inflight("c1").unwrap();
    recover_after_crash(&mut state);
    assert_eq!(
        state.tool_execution_ledger.get("c1").unwrap().status,
        ToolExecutionStatus::Unknown
    );
    let err = exec
        .drain_tools(
            &mut state,
            &AgentPrincipal::new("alice", ["tools.transfer"]),
            &Cancellation::new(),
        )
        .await
        .expect_err("non-idempotent unknown");
    assert!(err.to_string().contains("requires recovery"));
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn idempotent_unknown_may_retry() {
    let hits = Arc::new(AtomicUsize::new(0));
    let mut reg = ToolRegistry::new();
    reg.register(
        ToolDefinition::new("transfer", "tools.transfer").idempotent(true),
        Arc::new(CountingTool {
            hits: hits.clone(),
        }),
    );
    let exec = ApprovalExecutor::new(reg);
    let mut state = AgentRunState::new("r", "c", "pay", vec![schema_for("transfer", "h1")]);
    state
        .apply_model_response(ModelResponse {
            message: AgentMessage::assistant("tool"),
            tool_calls: vec![call(false, "h1")],
            usage: TokenUsage::default(),
            raw: None,
        })
        .unwrap();
    state.tool_execution_ledger.mark_inflight("c1").unwrap();
    recover_after_crash(&mut state);
    exec.drain_tools(
        &mut state,
        &AgentPrincipal::new("alice", ["tools.transfer"]),
        &Cancellation::new(),
    )
    .await
    .unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn changed_tool_schema_fails_closed() {
    let mut reg = ToolRegistry::new();
    reg.register(
        ToolDefinition::new("transfer", "tools.transfer"),
        Arc::new(CountingTool {
            hits: Arc::new(AtomicUsize::new(0)),
        }),
    );
    let exec = ApprovalExecutor::new(reg);
    let mut state = AgentRunState::new("r", "c", "pay", vec![schema_for("transfer", "h1")]);
    state
        .apply_model_response(ModelResponse {
            message: AgentMessage::assistant("tool"),
            tool_calls: vec![call(false, "h1")],
            usage: TokenUsage::default(),
            raw: None,
        })
        .unwrap();
    // Host rebuilt tools with a different schema hash.
    state.tools = vec![schema_for("transfer", "h2-changed")];
    let err = exec
        .drain_tools(
            &mut state,
            &AgentPrincipal::new("alice", ["tools.transfer"]),
            &Cancellation::new(),
        )
        .await
        .expect_err("schema drift");
    assert!(err.to_string().contains("schema drift"));
}
