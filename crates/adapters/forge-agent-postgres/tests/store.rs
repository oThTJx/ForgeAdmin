use forge_agent_postgres::{AgentRunClaim, MemoryClaimStore, ToolExecutionClaim};
use forge_contracts::agent::{
    AgentApprovalPolicy, AgentMessage, AgentRunState, AgentRunStore, ModelResponse, PendingToolCall,
    TokenUsage, ToolCallKey, ToolExecutionStatus, ToolOrigin, ToolSchema,
};
use serde_json::json;

fn schema() -> ToolSchema {
    ToolSchema::from_parts(
        "echo",
        "echo",
        json!({"type": "object", "properties": {"x": {"type": "integer"}}, "additionalProperties": false}),
        None,
        ToolOrigin::BuiltIn {
            name: "echo".into(),
        },
        AgentApprovalPolicy::None,
        "echo.invoke",
        "read_only",
        "not_applicable",
    )
}

fn state_with_tool() -> AgentRunState {
    let tool = schema();
    let mut state = AgentRunState::new("run-1", "conv-1", "hi", vec![tool.clone()]);
    state
        .apply_model_response(ModelResponse {
            message: AgentMessage::assistant("tool"),
            tool_calls: vec![PendingToolCall {
                tool_call_key: ToolCallKey::new(1, "c1"),
                provider_call_id: "c1".into(),
                name: "echo".into(),
                arguments: json!({"x": 1}),
                schema_hash: tool.fingerprint.schema_hash.clone(),
                approval: tool.approval,
                origin: tool.fingerprint.origin.clone(),
            }],
            usage: TokenUsage::default(),
            raw: None,
        })
        .unwrap();
    state
}

#[tokio::test]
async fn serialized_state_round_trips() {
    let store = MemoryClaimStore::new();
    let state = state_with_tool();
    let claim = store.save_claim_versioned(&state, None).unwrap();
    assert_eq!(claim.version, 1);
    let (_, loaded) = store
        .load_versioned("run-1")
        .await
        .unwrap()
        .expect("present");
    assert_eq!(loaded.run_id, state.run_id);
    assert_eq!(loaded.pending_tool_calls.len(), 1);
    assert_eq!(loaded.tool_execution_ledger.records.len(), 1);
}

#[tokio::test]
async fn optimistic_version_update_rejects_stale() {
    let store = MemoryClaimStore::new();
    let mut state = state_with_tool();
    let AgentRunClaim { version, .. } = store.save_claim_versioned(&state, None).unwrap();
    assert_eq!(version, 1);
    state.metadata.insert("k".into(), json!(1));
    let v2 = store.save_claim_versioned(&state, Some(1)).unwrap();
    assert_eq!(v2.version, 2);
    let err = store
        .save_claim_versioned(&state, Some(1))
        .expect_err("stale version");
    assert!(err.to_string().contains("version conflict"));
}

#[tokio::test]
async fn tool_claim_unique_by_call_id() {
    let store = MemoryClaimStore::new();
    let state = state_with_tool();
    store.save_claim_versioned(&state, None).unwrap();
    let claim = ToolExecutionClaim {
        run_id: "run-1".into(),
        tool_call_id: "c1".into(),
        tool_name: "echo".into(),
        arguments_hash: "abc".into(),
        status: ToolExecutionStatus::InFlight,
        attempt: 1,
    };
    assert!(store.claim_tool(claim.clone()).unwrap().is_some());
    assert!(
        store.claim_tool(claim).unwrap().is_none(),
        "duplicate claim must be rejected"
    );
}

#[tokio::test]
async fn restart_recovery_inflight_to_unknown() {
    let store = MemoryClaimStore::new();
    let state = state_with_tool();
    store.save_claim_versioned(&state, None).unwrap();
    store
        .claim_tool(ToolExecutionClaim {
            run_id: "run-1".into(),
            tool_call_id: "c1".into(),
            tool_name: "echo".into(),
            arguments_hash: "abc".into(),
            status: ToolExecutionStatus::InFlight,
            attempt: 1,
        })
        .unwrap();
    let n = store.recover_inflight("run-1").unwrap();
    assert_eq!(n, 1);
    assert_eq!(
        store.get_claim("run-1", "c1").unwrap().status,
        ToolExecutionStatus::Unknown
    );
}
