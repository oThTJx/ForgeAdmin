use forge_agent_postgres::{
    AgentRunClaim, MemoryClaimStore, ToolExecutionClaim,
};
use forge_contracts::agent::{
    AgentMessage, AgentRunState, AgentRunStore, ModelResponse, PendingToolCall, TokenUsage,
    ToolExecutionStatus, ToolSchema,
};
use serde_json::json;

fn schema() -> ToolSchema {
    ToolSchema {
        name: "echo".into(),
        description: "echo".into(),
        parameters: json!({}),
        schema_hash: "h1".into(),
    }
}

fn state_with_tool() -> AgentRunState {
    let mut state = AgentRunState::new("run-1", "conv-1", "hi", vec![schema()]);
    state
        .apply_model_response(ModelResponse {
            message: AgentMessage::assistant("tool"),
            tool_calls: vec![PendingToolCall {
                id: "c1".into(),
                name: "echo".into(),
                arguments: json!({"x": 1}),
                schema_hash: "h1".into(),
                requires_approval: false,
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
    let claim = store.save_versioned(&state, None).unwrap();
    assert_eq!(claim.version, 1);
    let loaded = store.load("run-1").await.unwrap().unwrap();
    assert_eq!(loaded.run_id, state.run_id);
    assert_eq!(loaded.pending_tool_calls.len(), 1);
    assert_eq!(loaded.tool_execution_ledger.records.len(), 1);
}

#[tokio::test]
async fn optimistic_version_update_rejects_stale() {
    let store = MemoryClaimStore::new();
    let mut state = state_with_tool();
    let AgentRunClaim { version, .. } = store.save_versioned(&state, None).unwrap();
    assert_eq!(version, 1);
    state.metadata.insert("k".into(), json!(1));
    let v2 = store.save_versioned(&state, Some(1)).unwrap();
    assert_eq!(v2.version, 2);
    let err = store
        .save_versioned(&state, Some(1))
        .expect_err("stale version");
    assert!(err.to_string().contains("version conflict"));
}

#[tokio::test]
async fn tool_claim_unique_by_call_id() {
    let store = MemoryClaimStore::new();
    let state = state_with_tool();
    store.save_versioned(&state, None).unwrap();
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
    store.save_versioned(&state, None).unwrap();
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

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn pg_store_round_trip_when_database_available() {
    let url = std::env::var("FORGE_DATABASE_URL").expect("FORGE_DATABASE_URL");
    let db = forge_data_postgres::PgDatabase::connect(&url)
        .await
        .expect("connect");
    let store = forge_agent_postgres::PgAgentRunStore::migrate(db)
        .await
        .expect("migrate");
    let state = state_with_tool();
    store.save(&state).await.expect("save");
    let loaded = store.load("run-1").await.expect("load").expect("present");
    assert_eq!(loaded.conversation_id, "conv-1");
    let _n = store.recover_inflight("run-1").await.expect("recover");
    store.delete("run-1").await.expect("delete");
}
