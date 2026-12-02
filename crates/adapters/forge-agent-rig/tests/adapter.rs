//! Rig adapter conformance (Plan 05 Task 9).

use forge_agent::{
    AgentRunStatus, AgentRunStore, AgentStep, AgentStreamEvent, ApprovalDecision,
    MemoryAgentRunStore, PendingToolCall, TokenUsage, ToolExecutionStatus, ToolSchema,
};
use forge_agent_rig::{ledger_status, RigAgentAdapter, RigModelGateway, RigRunMapping};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn echo_tool() -> ToolSchema {
    ToolSchema {
        name: "echo".into(),
        description: "echo".into(),
        parameters: json!({}),
        schema_hash: "echo-v1".into(),
    }
}

fn transfer_tool() -> ToolSchema {
    ToolSchema {
        name: "transfer".into(),
        description: "transfer".into(),
        parameters: json!({"amount": {"type": "number"}}),
        schema_hash: "transfer-v1".into(),
    }
}

fn call(name: &str, hash: &str, requires_approval: bool) -> PendingToolCall {
    PendingToolCall {
        id: "c1".into(),
        name: name.into(),
        arguments: json!({"amount": 10}),
        schema_hash: hash.into(),
        requires_approval,
    }
}

#[tokio::test]
async fn persistence_round_trips_paused_run() {
    let model = Arc::new(RigModelGateway::new());
    model.push_tools(
        "calling",
        vec![call("echo", "echo-v1", false)],
        TokenUsage {
            input_tokens: 3,
            output_tokens: 2,
        },
    );
    model.push_text(
        "done",
        TokenUsage {
            input_tokens: 1,
            output_tokens: 1,
        },
    );

    let hits = Arc::new(AtomicUsize::new(0));
    let hits_c = hits.clone();
    let mut adapter = RigAgentAdapter::new(model);
    adapter.register_tool(
        "echo",
        Arc::new(move |_c| {
            hits_c.fetch_add(1, Ordering::SeqCst);
            "ok".into()
        }),
    );

    let store = MemoryAgentRunStore::new();
    let mut state = adapter.start("run-p", "conv", "hi", vec![echo_tool()]);
    let step = adapter
        .drive_until_pause_or_done(&store, &mut state)
        .await
        .expect("drive");
    assert!(matches!(step, AgentStep::Done { .. }));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert_eq!(state.usage.total(), 7);

    let loaded = store.load("run-p").await.unwrap().expect("saved");
    assert_eq!(loaded.status, AgentRunStatus::Done);
    assert_eq!(
        ledger_status(&loaded, "c1"),
        Some(ToolExecutionStatus::Succeeded)
    );
}

#[tokio::test]
async fn tool_call_usage_and_streaming() {
    let model = Arc::new(RigModelGateway::new());
    model.push_tools(
        "partial",
        vec![call("echo", "echo-v1", false)],
        TokenUsage {
            input_tokens: 4,
            output_tokens: 1,
        },
    );
    model.push_text("final", TokenUsage::default());

    let mut adapter = RigAgentAdapter::new(model);
    adapter.register_tool("echo", Arc::new(|_| "pong".into()));
    let store = MemoryAgentRunStore::new();
    let mut state = adapter.start("run-s", "c", "stream me", vec![echo_tool()]);
    adapter
        .drive_until_pause_or_done(&store, &mut state)
        .await
        .unwrap();

    let kinds: Vec<_> = adapter
        .stream_events()
        .iter()
        .map(|e| match e {
            AgentStreamEvent::RunStarted { .. } => "start",
            AgentStreamEvent::TextDelta { .. } => "text",
            AgentStreamEvent::ToolCall { .. } => "tool",
            AgentStreamEvent::ToolResult { .. } => "result",
            AgentStreamEvent::RunFinished { .. } => "finish",
            _ => "other",
        })
        .collect();
    assert!(kinds.contains(&"start"));
    assert!(kinds.contains(&"text"));
    assert!(kinds.contains(&"tool"));
    assert!(kinds.contains(&"result"));
    assert!(kinds.contains(&"finish"));
    assert!(state.usage.total() >= 5);
}

#[tokio::test]
async fn approval_pause_resume_and_continue() {
    let model = Arc::new(RigModelGateway::new());
    model.push_tools(
        "need approve",
        vec![call("transfer", "transfer-v1", true)],
        TokenUsage::default(),
    );
    model.push_text("transferred", TokenUsage::default());

    let hits = Arc::new(AtomicUsize::new(0));
    let hits_c = hits.clone();
    let mut adapter = RigAgentAdapter::new(model);
    adapter.register_tool(
        "transfer",
        Arc::new(move |_| {
            hits_c.fetch_add(1, Ordering::SeqCst);
            "sent".into()
        }),
    );

    let store = MemoryAgentRunStore::new();
    let mut state = adapter.start("run-a", "c", "pay", vec![transfer_tool()]);
    let step = adapter
        .drive_until_pause_or_done(&store, &mut state)
        .await
        .unwrap();
    assert!(matches!(step, AgentStep::AwaitApproval { .. }));
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    // Persist + resume with identical tool set.
    let mut resumed = adapter
        .resume(&store, "run-a", &[transfer_tool()])
        .await
        .unwrap();
    assert!(matches!(
        resumed.next_step(),
        AgentStep::AwaitApproval { .. }
    ));

    let done = adapter
        .approve_and_continue(&store, &mut resumed, "c1", ApprovalDecision::Approved)
        .await
        .unwrap();
    assert!(matches!(done, AgentStep::Done { .. }));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn tool_identity_fails_closed_on_schema_drift() {
    let model = Arc::new(RigModelGateway::new());
    model.push_tools(
        "tool",
        vec![call("echo", "echo-v1", false)],
        TokenUsage::default(),
    );

    let mut adapter = RigAgentAdapter::new(model);
    adapter.register_tool("echo", Arc::new(|_| "x".into()));
    let store = MemoryAgentRunStore::new();
    let mut state = adapter.start("run-d", "c", "hi", vec![echo_tool()]);
    // Force drift before drive completes tools: mutate advertised hash in bridge via resume.
    // First apply model so pending exists, then resume with wrong hash.
    let _ = adapter
        .drive_until_pause_or_done(&store, &mut state)
        .await; // may succeed fully if no pause — re-script path:

    // Dedicated path: save mid-tools by applying manually through approval-less tool with pause via store.
    let model2 = Arc::new(RigModelGateway::new());
    model2.push_tools(
        "tool",
        vec![call("echo", "echo-v1", true)],
        TokenUsage::default(),
    );
    let mut adapter2 = RigAgentAdapter::new(model2);
    let store2 = MemoryAgentRunStore::new();
    let mut state2 = adapter2.start("run-d2", "c", "hi", vec![echo_tool()]);
    adapter2
        .drive_until_pause_or_done(&store2, &mut state2)
        .await
        .unwrap();
    assert_eq!(state2.status, AgentRunStatus::AwaitingApproval);

    let drifted = ToolSchema {
        name: "echo".into(),
        description: "echo".into(),
        parameters: json!({}),
        schema_hash: "echo-v2".into(),
    };
    let err = adapter2
        .resume(&store2, "run-d2", &[drifted])
        .await
        .expect_err("drift");
    assert!(
        err.to_string().contains("tool_identity") || format!("{err:?}").contains("tool_identity"),
        "{err}"
    );
}

#[tokio::test]
async fn reject_skips_side_effects() {
    let model = Arc::new(RigModelGateway::new());
    model.push_tools(
        "need approve",
        vec![call("transfer", "transfer-v1", true)],
        TokenUsage::default(),
    );
    model.push_text("noted", TokenUsage::default());

    let hits = Arc::new(AtomicUsize::new(0));
    let hits_c = hits.clone();
    let mut adapter = RigAgentAdapter::new(model);
    adapter.register_tool(
        "transfer",
        Arc::new(move |_| {
            hits_c.fetch_add(1, Ordering::SeqCst);
            "sent".into()
        }),
    );
    let store = MemoryAgentRunStore::new();
    let mut state = adapter.start("run-r", "c", "pay", vec![transfer_tool()]);
    adapter
        .drive_until_pause_or_done(&store, &mut state)
        .await
        .unwrap();
    adapter
        .approve_and_continue(&store, &mut state, "c1", ApprovalDecision::Denied)
        .await
        .unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    assert_eq!(state.status, AgentRunStatus::Done);
}

#[test]
fn mapping_round_trips_without_provider_objects() {
    let tools = vec![echo_tool()];
    let state = forge_agent::AgentRunState::new("r", "c", "hi", tools);
    let rig = RigRunMapping::from_forge(&state);
    let raw = serde_json::to_value(&rig).unwrap();
    assert!(raw.get("provider").is_none());
    assert!(raw.get("client").is_none());
    let restored = RigRunMapping::into_forge(&rig, "c").unwrap();
    assert_eq!(restored.run_id, "r");
    assert!(matches!(
        restored.next_step(),
        AgentStep::CallModel { .. }
    ));
}
