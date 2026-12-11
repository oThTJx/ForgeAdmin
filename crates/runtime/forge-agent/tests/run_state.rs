use forge_agent::{
    AgentApprovalPolicy, AgentContractError, AgentMessage, AgentRole, AgentRunState,
    AgentRunStatus, ApprovalDecision, ModelResponse, PendingToolCall, TokenUsage, ToolCallKey,
    ToolOrigin, ToolSchema, AGENT_RUN_FORMAT,
};
use serde_json::json;

fn transfer_tool() -> ToolSchema {
    ToolSchema::from_parts(
        "transfer",
        "move funds",
        json!({"type": "object", "properties": {"amount": {"type": "integer"}}, "additionalProperties": false}),
        None,
        ToolOrigin::BuiltIn {
            name: "transfer".into(),
        },
        AgentApprovalPolicy::ConfirmByActor,
        "transfer.invoke",
        "mutating",
        "supported",
    )
}

fn read_tool() -> ToolSchema {
    ToolSchema::from_parts(
        "read_balance",
        "read balance",
        json!({"type": "object", "properties": {}, "additionalProperties": false}),
        None,
        ToolOrigin::BuiltIn {
            name: "read_balance".into(),
        },
        AgentApprovalPolicy::None,
        "balance.read",
        "read_only",
        "not_applicable",
    )
}

fn sample_call(tool: &ToolSchema, provider_id: &str, turn: u32) -> PendingToolCall {
    PendingToolCall {
        tool_call_key: ToolCallKey::new(turn, provider_id),
        provider_call_id: provider_id.into(),
        name: tool.name.clone(),
        arguments: json!({"amount": 500}),
        schema_hash: tool.fingerprint.schema_hash.clone(),
        approval: tool.approval,
        origin: tool.fingerprint.origin.clone(),
    }
}

#[test]
fn system_prompt_is_queued_with_the_model_call() {
    let state = AgentRunState::with_history_and_system(
        "r1",
        "c1",
        "hello",
        Vec::new(),
        Some("SYSTEM".into()),
        Vec::new(),
    )
    .unwrap();
    assert_eq!(
        state
            .pending_model_call
            .as_ref()
            .and_then(|r| r.system.as_deref()),
        Some("SYSTEM"),
    );
    assert_eq!(state.system.as_deref(), Some("SYSTEM"));
}

#[test]
fn invalid_transition_fails() {
    let mut state = AgentRunState::new("r1", "c1", "hi", vec![transfer_tool()]);
    let err = state
        .apply_tool_results(vec![("call_1".into(), "x".into())])
        .expect_err("tools before model");
    assert!(matches!(err, AgentContractError::InvalidTransition(_)));
}

#[test]
fn multi_call_history_preserves_ids() {
    let transfer = transfer_tool();
    let read = read_tool();
    let mut state = AgentRunState::new("r1", "c1", "hi", vec![read.clone(), transfer.clone()]);
    let c1 = sample_call(&read, "c1", 1);
    let c2 = sample_call(&transfer, "c2", 1);
    // Override amount for read
    let mut c1 = c1;
    c1.arguments = json!({});

    state
        .apply_model_response(ModelResponse {
            message: AgentMessage::assistant_with_calls("tooling", vec![c1.clone(), c2.clone()]),
            tool_calls: vec![c1.clone(), c2.clone()],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        })
        .unwrap();

    let assistant = state.messages.last().unwrap();
    assert_eq!(assistant.role, AgentRole::Assistant);
    assert_eq!(assistant.tool_calls.len(), 2);
    assert_eq!(assistant.tool_calls[0].provider_call_id, "c1");
    assert_eq!(assistant.tool_calls[1].provider_call_id, "c2");

    // Mixed batch: read executes first; write waits for approval.
    assert_eq!(state.status, AgentRunStatus::AwaitingTools);
    let prefix = state.executable_prefix();
    assert_eq!(prefix.len(), 1);
    assert_eq!(prefix[0].provider_call_id, "c1");

    assert_eq!(state.tool_calls_used, 0);
    state
        .tool_execution_ledger
        .mark_inflight(c1.tool_call_key.as_str())
        .unwrap();
    state
        .tool_execution_ledger
        .mark_succeeded(c1.tool_call_key.as_str(), json!("ok"))
        .unwrap();
    state
        .apply_tool_results(vec![(c1.tool_call_key.as_str().into(), "ok".into())])
        .unwrap();
    assert_eq!(state.tool_calls_used, 1);
    assert_eq!(state.status, AgentRunStatus::AwaitingApproval);

    state
        .resolve_approval(
            c2.tool_call_key.as_str(),
            ApprovalDecision::Approved,
            None,
            Some("reviewer".into()),
        )
        .unwrap();
    assert_eq!(state.status, AgentRunStatus::AwaitingTools);

    state
        .tool_execution_ledger
        .mark_inflight(c2.tool_call_key.as_str())
        .unwrap();
    state
        .tool_execution_ledger
        .mark_succeeded(c2.tool_call_key.as_str(), json!("moved"))
        .unwrap();
    state
        .apply_tool_results(vec![(c2.tool_call_key.as_str().into(), "moved".into())])
        .unwrap();

    assert_eq!(state.status, AgentRunStatus::AwaitingModel);
    let req = state
        .pending_model_call
        .as_ref()
        .expect("pending model call after tool results");
    let roles: Vec<_> = req.messages.iter().map(|m| m.role).collect();
    assert!(roles.contains(&AgentRole::Assistant));
    assert_eq!(
        req.messages
            .iter()
            .filter(|m| m.role == AgentRole::Tool)
            .count(),
        2
    );
    let tool_ids: Vec<_> = req
        .messages
        .iter()
        .filter(|m| m.role == AgentRole::Tool)
        .filter_map(|m| m.tool_call_id.clone())
        .collect();
    assert_eq!(tool_ids, vec!["c1".to_string(), "c2".to_string()]);
}

#[test]
fn completed_step_is_not_replayed() {
    let tool = transfer_tool();
    // Make it auto-executable for this ledger test.
    let mut tool = tool;
    tool.approval = AgentApprovalPolicy::None;
    let call = sample_call(&tool, "call_1", 1);
    let mut state = AgentRunState::new("r1", "c1", "hi", vec![tool]);
    state
        .apply_model_response(ModelResponse {
            message: AgentMessage::assistant("tool"),
            tool_calls: vec![call.clone()],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        })
        .unwrap();
    let key = call.tool_call_key.as_str();
    state.tool_execution_ledger.mark_inflight(key).unwrap();
    state
        .tool_execution_ledger
        .mark_succeeded(key, json!("ok"))
        .unwrap();

    let err = state
        .tool_execution_ledger
        .mark_inflight(key)
        .expect_err("replay execute");
    assert!(matches!(err, AgentContractError::ToolLedger(_)));

    state
        .apply_tool_results(vec![(key.into(), "ok".into())])
        .expect("feed cached");
}

#[test]
fn pending_model_call_reemitted_without_consuming_turn() {
    let state = AgentRunState::new("r1", "c1", "hello", vec![transfer_tool()]);
    assert_eq!(state.turn, 0);
    assert_eq!(state.status, AgentRunStatus::AwaitingModel);
    let a = state.pending_model_call.clone().expect("queued model");
    let b = state.pending_model_call.clone().expect("queued model");
    assert_eq!(state.turn, 0, "peeking must not consume turn");
    assert_eq!(a.turn, b.turn);
    assert_eq!(a.turn, 1);
}

#[test]
fn unknown_format_fails_deserialize() {
    let mut state = AgentRunState::new("r1", "c1", "hi", vec![]);
    state.format_version = 99;
    let bytes = serde_json::to_vec(&state).unwrap();
    let err = AgentRunState::from_json(&bytes).expect_err("unknown");
    assert_eq!(err, AgentContractError::UnknownFormatVersion(99));
}

#[test]
fn format_v1_is_rejected() {
    let value = json!({
        "format_version": 1,
        "run_id": "r1",
        "conversation_id": "c1",
        "status": "awaiting_model",
        "turn": 0,
        "input": "hi",
        "messages": [{"role": "user", "content": "hi"}],
        "usage": { "input_tokens": 0, "output_tokens": 0 },
        "pending_tool_calls": [],
        "approval_state": { "entries": {} },
        "tool_execution_ledger": { "records": {} },
        "guardrail_results": [],
        "trace_context": { "trace_id": "00", "span_id": "00", "sampled": false },
        "metadata": {},
        "tools": []
    });
    let bytes = serde_json::to_vec(&value).unwrap();
    let err = AgentRunState::from_json(&bytes).expect_err("v1");
    assert_eq!(err, AgentContractError::UnknownFormatVersion(1));
}

#[test]
fn usage_turn_trace_metadata_round_trip() {
    let mut state = AgentRunState::new("r1", "c1", "hi", vec![transfer_tool()]);
    state.metadata.insert("tenant".into(), json!("acme"));
    state
        .apply_model_response(ModelResponse {
            message: AgentMessage::assistant("done"),
            tool_calls: vec![],
            usage: TokenUsage {
                input_tokens: 10,
                output_tokens: 4,
            },
            raw: None,
        })
        .unwrap();
    assert_eq!(state.turn, 1);
    assert_eq!(state.usage.total(), 14);
    assert_eq!(state.status, AgentRunStatus::Done);

    let bytes = state.to_json().unwrap();
    let restored = AgentRunState::from_json(&bytes).unwrap();
    assert_eq!(restored.format_version, AGENT_RUN_FORMAT);
    assert_eq!(restored.usage, state.usage);
    assert_eq!(restored.turn, 1);
    assert_eq!(restored.trace_context, state.trace_context);
    assert_eq!(restored.metadata.get("tenant"), Some(&json!("acme")));
}

#[test]
fn description_change_alters_schema_hash() {
    let a = transfer_tool();
    let mut b = transfer_tool();
    b.description = "move funds carefully".into();
    let b = ToolSchema::from_parts(
        b.name,
        "move funds carefully",
        b.parameters,
        None,
        b.fingerprint.origin,
        b.approval,
        "transfer.invoke",
        "mutating",
        "supported",
    );
    assert_ne!(a.fingerprint.schema_hash, b.fingerprint.schema_hash);
}

#[test]
fn policy_change_alters_policy_hash() {
    let a = transfer_tool();
    let b = ToolSchema::from_parts(
        "transfer",
        "move funds",
        a.parameters.clone(),
        None,
        a.fingerprint.origin.clone(),
        AgentApprovalPolicy::IndependentReview,
        "transfer.invoke",
        "destructive",
        "required",
    );
    assert_ne!(a.fingerprint.policy_hash, b.fingerprint.policy_hash);
}

#[test]
fn origin_version_bump_detected_on_resume() {
    let tool = transfer_tool();
    let mut state = AgentRunState::new("r1", "c1", "hi", vec![tool.clone()]);
    let call = sample_call(&tool, "c1", 1);
    state
        .apply_model_response(ModelResponse {
            message: AgentMessage::assistant("x"),
            tool_calls: vec![call],
            usage: TokenUsage::default(),
            raw: None,
        })
        .unwrap();
    let mut bumped = tool.clone();
    bumped.fingerprint.origin = ToolOrigin::Capability {
        id: "transfer".into(),
        version: semver::Version::new(2, 0, 0),
    };
    let err = state
        .assert_tool_catalog_compatible(&[bumped])
        .expect_err("version bump");
    assert!(matches!(err, AgentContractError::InvalidTransition(_)));
}

#[test]
fn destructive_cannot_be_self_approved() {
    let tool = ToolSchema::from_parts(
        "wipe",
        "wipe data",
        json!({"type": "object", "properties": {}, "additionalProperties": false}),
        None,
        ToolOrigin::BuiltIn {
            name: "wipe".into(),
        },
        AgentApprovalPolicy::IndependentReview,
        "wipe.invoke",
        "destructive",
        "required",
    );
    let mut state = AgentRunState::new("r1", "c1", "hi", vec![tool.clone()]);
    state
        .metadata
        .insert("actor_user_id".into(), json!("owner"));
    let call = sample_call(&tool, "w1", 1);
    state
        .apply_model_response(ModelResponse {
            message: AgentMessage::assistant("x"),
            tool_calls: vec![call.clone()],
            usage: TokenUsage::default(),
            raw: None,
        })
        .unwrap();
    assert_eq!(state.status, AgentRunStatus::AwaitingApproval);
    let err = state
        .resolve_approval(
            call.tool_call_key.as_str(),
            ApprovalDecision::Approved,
            None,
            Some("owner".into()),
        )
        .expect_err("self approve");
    assert!(matches!(err, AgentContractError::InvalidTransition(_)));
}

#[test]
fn approval_advances_to_tools() {
    let tool = transfer_tool();
    let mut state = AgentRunState::new("r1", "c1", "hi", vec![tool.clone()]);
    let call = sample_call(&tool, "call_1", 1);
    state
        .apply_model_response(ModelResponse {
            message: AgentMessage::assistant("need approval"),
            tool_calls: vec![call.clone()],
            usage: TokenUsage::default(),
            raw: None,
        })
        .unwrap();
    assert_eq!(state.status, AgentRunStatus::AwaitingApproval);
    state
        .resolve_approval(
            call.tool_call_key.as_str(),
            ApprovalDecision::Approved,
            None,
            Some("reviewer".into()),
        )
        .unwrap();
    assert_eq!(state.status, AgentRunStatus::AwaitingTools);
}
