use forge_agent::{
    ApprovalDecision, AgentContractError, AgentMessage, AgentRunState, AgentRunStatus, AgentStep,
    ModelResponse, PendingToolCall, TokenUsage, ToolSchema, AGENT_RUN_FORMAT,
};
use serde_json::json;

fn transfer_tool() -> ToolSchema {
    ToolSchema {
        name: "transfer".into(),
        description: "move funds".into(),
        parameters: json!({"type": "object"}),
        schema_hash: "transfer-v1".into(),
    }
}

fn sample_call(requires_approval: bool) -> PendingToolCall {
    PendingToolCall {
        id: "call_1".into(),
        name: "transfer".into(),
        arguments: json!({"amount": 500}),
        schema_hash: "transfer-v1".into(),
        requires_approval,
    }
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
fn completed_step_is_not_replayed() {
    let mut state = AgentRunState::new("r1", "c1", "hi", vec![transfer_tool()]);
    state
        .apply_model_response(ModelResponse {
            message: AgentMessage::assistant("tool"),
            tool_calls: vec![sample_call(false)],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        })
        .unwrap();
    state
        .tool_execution_ledger
        .mark_inflight("call_1")
        .unwrap();
    state
        .tool_execution_ledger
        .mark_succeeded("call_1", json!("ok"))
        .unwrap();

    let err = state
        .tool_execution_ledger
        .mark_inflight("call_1")
        .expect_err("replay execute");
    assert!(matches!(err, AgentContractError::ToolLedger(_)));

    // Cached result may still be written into the conversation once.
    state
        .apply_tool_results(vec![("call_1".into(), "ok".into())])
        .expect("feed cached");
}

#[test]
fn pending_model_call_reemitted_without_consuming_turn() {
    let state = AgentRunState::new("r1", "c1", "hello", vec![transfer_tool()]);
    assert_eq!(state.turn, 0);
    let step1 = state.next_step();
    let step2 = state.next_step();
    assert!(matches!(step1, AgentStep::CallModel { .. }));
    assert!(matches!(step2, AgentStep::CallModel { .. }));
    assert_eq!(state.turn, 0, "peeking must not consume turn");
    match (step1, step2) {
        (AgentStep::CallModel { request: a }, AgentStep::CallModel { request: b }) => {
            assert_eq!(a.turn, b.turn);
            assert_eq!(a.turn, 1);
        }
        _ => unreachable!(),
    }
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
fn approval_gate_then_tools() {
    let mut state = AgentRunState::new("r1", "c1", "pay", vec![transfer_tool()]);
    state
        .apply_model_response(ModelResponse {
            message: AgentMessage::assistant("need tool"),
            tool_calls: vec![sample_call(true)],
            usage: TokenUsage::default(),
            raw: None,
        })
        .unwrap();
    assert!(matches!(state.next_step(), AgentStep::AwaitApproval { .. }));
    state
        .resolve_approval("call_1", ApprovalDecision::Approved, None)
        .unwrap();
    assert!(matches!(state.next_step(), AgentStep::CallTools { .. }));
}
