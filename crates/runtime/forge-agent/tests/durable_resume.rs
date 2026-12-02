use forge_agent::{
    ApprovalDecision, AgentMessage, AgentRunState, AgentRunStatus, AgentRunStore, AgentStep,
    FileAgentRunStore, MemoryAgentRunStore, ModelResponse, PendingToolCall, TokenUsage,
    ToolExecutionStatus, ToolSchema,
};
use serde_json::json;
use std::sync::Arc;

fn tool() -> ToolSchema {
    ToolSchema {
        name: "echo".into(),
        description: "echo".into(),
        parameters: json!({}),
        schema_hash: "echo-v1".into(),
    }
}

fn call() -> PendingToolCall {
    PendingToolCall {
        id: "t1".into(),
        name: "echo".into(),
        arguments: json!({"x": 1}),
        schema_hash: "echo-v1".into(),
        requires_approval: true,
    }
}

#[tokio::test]
async fn memory_store_round_trips_paused_run() {
    let store = Arc::new(MemoryAgentRunStore::new());
    let mut state = AgentRunState::new("run-a", "conv", "hello", vec![tool()]);
    state
        .apply_model_response(ModelResponse {
            message: AgentMessage::assistant("tool"),
            tool_calls: vec![call()],
            usage: TokenUsage {
                input_tokens: 2,
                output_tokens: 1,
            },
            raw: None,
        })
        .unwrap();
    assert_eq!(state.status, AgentRunStatus::AwaitingApproval);
    store.save(&state).await.unwrap();

    let loaded = store.load("run-a").await.unwrap().expect("present");
    assert!(matches!(loaded.next_step(), AgentStep::AwaitApproval { .. }));
    assert_eq!(loaded.usage.total(), 3);
}

#[tokio::test]
async fn file_store_survives_approval_and_tool_completion() {
    let dir = std::env::temp_dir().join(format!(
        "forge-agent-run-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let store = FileAgentRunStore::new(&dir).unwrap();
    let mut state = AgentRunState::new("run-b", "conv", "hello", vec![tool()]);
    state
        .apply_model_response(ModelResponse {
            message: AgentMessage::assistant("tool"),
            tool_calls: vec![call()],
            usage: TokenUsage::default(),
            raw: None,
        })
        .unwrap();
    store.save(&state).await.unwrap();

    let mut resumed = store.load("run-b").await.unwrap().unwrap();
    resumed
        .resolve_approval("t1", ApprovalDecision::Approved, None)
        .unwrap();
    resumed
        .tool_execution_ledger
        .mark_inflight("t1")
        .unwrap();
    resumed
        .tool_execution_ledger
        .mark_succeeded("t1", json!("echoed"))
        .unwrap();
    assert_eq!(
        resumed
            .tool_execution_ledger
            .get("t1")
            .unwrap()
            .result_or_error
            .as_ref()
            .unwrap(),
        &json!("echoed")
    );
    store.save(&resumed).await.unwrap();

    let paused = store.load("run-b").await.unwrap().unwrap();
    assert_eq!(
        paused.tool_execution_ledger.get("t1").unwrap().status,
        ToolExecutionStatus::Succeeded
    );
    assert_eq!(paused.status, AgentRunStatus::AwaitingTools);
    assert!(matches!(paused.next_step(), AgentStep::CallTools { .. }));
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn crash_recovery_marks_inflight_unknown() {
    let mut state = AgentRunState::new("run-c", "conv", "x", vec![tool()]);
    state
        .apply_model_response(ModelResponse {
            message: AgentMessage::assistant("tool"),
            tool_calls: vec![PendingToolCall {
                requires_approval: false,
                ..call()
            }],
            usage: TokenUsage::default(),
            raw: None,
        })
        .unwrap();
    state.tool_execution_ledger.mark_inflight("t1").unwrap();
    state.tool_execution_ledger.recover_crash();
    assert_eq!(
        state.tool_execution_ledger.get("t1").unwrap().status,
        ToolExecutionStatus::Unknown
    );
}
