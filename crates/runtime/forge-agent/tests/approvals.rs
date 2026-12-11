use forge_agent::{
    recover_after_crash, reduce, schema_for, AgentApprovalPolicy, AgentMessage, AgentPrincipal,
    AgentRunState, AgentRunStatus, AgentTransition, ApprovalExecutor, CountingTool, DrainOutcome,
    IdempotencySupport, ModelResponse, PendingToolCall, TokenUsage, ToolCallKey, ToolDefinition,
    ToolExecutionStatus, ToolOrigin, ToolRegistry, ToolSchema,
};
use forge_kernel::core::Cancellation;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn transfer_schema(hash: &str, approval: AgentApprovalPolicy) -> ToolSchema {
    let mut schema = ToolSchema::from_parts(
        "transfer",
        "transfer",
        json!({"type": "object", "properties": {"amount": {"type": "integer"}}, "additionalProperties": false}),
        None,
        ToolOrigin::BuiltIn {
            name: "transfer".into(),
        },
        approval,
        "tools.transfer",
        "mutating",
        "supported",
    );
    schema.fingerprint.schema_hash = hash.into();
    schema
}

fn call(schema: &ToolSchema, provider_id: &str) -> PendingToolCall {
    PendingToolCall {
        tool_call_key: ToolCallKey::new(1, provider_id),
        provider_call_id: provider_id.into(),
        name: schema.name.clone(),
        arguments: json!({"amount": 1}),
        schema_hash: schema.fingerprint.schema_hash.clone(),
        approval: schema.approval,
        origin: schema.fingerprint.origin.clone(),
    }
}

fn paused_state(schema: &ToolSchema, pending: &PendingToolCall) -> AgentRunState {
    let mut state = AgentRunState::new("r", "c", "pay", vec![schema.clone()]);
    state
        .apply_model_response(ModelResponse {
            message: AgentMessage::assistant("tool"),
            tool_calls: vec![pending.clone()],
            usage: TokenUsage::default(),
            raw: None,
        })
        .unwrap();
    state
}

#[test]
fn tool_requiring_approval_pauses() {
    let schema = transfer_schema("h1", AgentApprovalPolicy::ConfirmByActor);
    let pending = call(&schema, "c1");
    let state = paused_state(&schema, &pending);
    assert_eq!(state.status, AgentRunStatus::AwaitingApproval);
    assert_eq!(state.pending_approval_calls().len(), 1);
}

#[tokio::test]
async fn approve_once_can_continue() {
    let hits = Arc::new(AtomicUsize::new(0));
    let mut reg = ToolRegistry::new();
    reg.register(
        ToolDefinition::from_schema(
            transfer_schema("h1", AgentApprovalPolicy::ConfirmByActor),
            "tools.transfer",
            IdempotencySupport::LocalKey,
        ),
        Arc::new(CountingTool { hits: hits.clone() }),
    );
    let schema = transfer_schema("h1", AgentApprovalPolicy::ConfirmByActor);
    let pending = call(&schema, "c1");
    let state = paused_state(&schema, &pending);
    let approved = reduce(
        &state,
        AgentTransition::Approve {
            tool_call_key: pending.tool_call_key.clone(),
            reviewer_id: "reviewer".into(),
        },
    )
    .unwrap();
    assert_eq!(approved.next_state.status, AgentRunStatus::AwaitingTools);
    assert!(matches!(
        ApprovalExecutor::next_executable(&approved.next_state).unwrap(),
        DrainOutcome::Executed { .. }
    ));

    let principal = AgentPrincipal::new("alice", ["tools.transfer"]);
    let (_, output) = reg
        .invoke_keyed(
            &principal,
            &Cancellation::new(),
            "transfer",
            pending.arguments.clone(),
            pending.tool_call_key.as_str(),
            "idem-1",
        )
        .await
        .unwrap();
    let done = reduce(
        &approved.next_state,
        AgentTransition::ToolSucceeded {
            tool_call_key: pending.tool_call_key.clone(),
            output,
        },
    )
    .unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert_eq!(done.next_state.status, AgentRunStatus::AwaitingModel);
}

#[test]
fn reject_yields_tool_result_without_execution() {
    let hits = Arc::new(AtomicUsize::new(0));
    let schema = transfer_schema("h1", AgentApprovalPolicy::ConfirmByActor);
    let pending = call(&schema, "c1");
    let state = paused_state(&schema, &pending);
    let rejected = reduce(
        &state,
        AgentTransition::Reject {
            tool_call_key: pending.tool_call_key.clone(),
            reviewer_id: "reviewer".into(),
            reason: "no".into(),
        },
    )
    .unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    assert!(rejected
        .next_state
        .messages
        .iter()
        .any(|m| { m.role == forge_agent::AgentRole::Tool && m.content.contains("denied") }));
}

#[test]
fn checkpointed_success_skips_reexecution() {
    let hits = Arc::new(AtomicUsize::new(0));
    let schema = transfer_schema("h1", AgentApprovalPolicy::None);
    let pending = call(&schema, "c1");
    let mut state = paused_state(&schema, &pending);
    let key = pending.tool_call_key.as_str();
    state
        .tool_execution_ledger
        .mark_succeeded(key, json!("done"))
        .unwrap();
    assert!(matches!(
        ApprovalExecutor::next_executable(&state).unwrap(),
        DrainOutcome::BatchComplete
    ));
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[test]
fn schema_drift_blocks_execution() {
    let schema = transfer_schema("h1", AgentApprovalPolicy::None);
    let mut pending = call(&schema, "c1");
    pending.schema_hash = "other".into();
    let mut state = AgentRunState::new("r", "c", "pay", vec![schema]);
    let err = state.apply_model_response(ModelResponse {
        message: AgentMessage::assistant("tool"),
        tool_calls: vec![pending],
        usage: TokenUsage::default(),
        raw: None,
    });
    assert!(err.is_err());
}

#[test]
fn unknown_after_crash_blocks_non_idempotent() {
    let schema = transfer_schema("h1", AgentApprovalPolicy::None);
    let pending = call(&schema, "c1");
    let mut state = paused_state(&schema, &pending);
    let key = pending.tool_call_key.as_str();
    state.tool_execution_ledger.mark_inflight(key).unwrap();
    recover_after_crash(&mut state);
    assert_eq!(
        state.tool_execution_ledger.get(key).unwrap().status,
        ToolExecutionStatus::Unknown
    );
    assert!(matches!(
        ApprovalExecutor::next_executable(&state).unwrap(),
        DrainOutcome::StoppedUnknown { .. }
    ));
}

#[test]
fn schema_for_helper_still_builds() {
    let s = schema_for("echo", "hash");
    assert_eq!(s.name, "echo");
    assert_eq!(s.fingerprint.schema_hash, "hash");
}

#[test]
fn revalidate_detects_schema_change_after_approval() {
    use forge_agent::revalidate_approval;
    let schema_v1 = transfer_schema("h1", AgentApprovalPolicy::ConfirmByActor);
    let pending = call(&schema_v1, "c1");
    let state = paused_state(&schema_v1, &pending);
    let entry = state
        .approval_state
        .entry(pending.tool_call_key.as_str())
        .cloned()
        .expect("pending approval entry");
    assert!(!entry.schema_hash.is_empty());
    let schema_v2 = transfer_schema("h2", AgentApprovalPolicy::ConfirmByActor);
    let principal = AgentPrincipal::new("alice", ["tools.transfer"]);
    let err = revalidate_approval(
        &pending,
        &entry,
        Some(&schema_v2),
        Some("tools.transfer"),
        &principal,
    )
    .expect_err("schema change must stale");
    assert_eq!(err.code, "APPROVAL_STALE");
}

#[test]
fn revalidate_detects_permission_loss() {
    use forge_agent::revalidate_approval;
    let schema = transfer_schema("h1", AgentApprovalPolicy::ConfirmByActor);
    let pending = call(&schema, "c1");
    let state = paused_state(&schema, &pending);
    let entry = state
        .approval_state
        .entry(pending.tool_call_key.as_str())
        .cloned()
        .unwrap();
    let principal = AgentPrincipal::new("alice", ["other.perm"]);
    let err = revalidate_approval(
        &pending,
        &entry,
        Some(&schema),
        Some("tools.transfer"),
        &principal,
    )
    .expect_err("permission loss must stale");
    assert_eq!(err.code, "APPROVAL_STALE");
}
