//! Rig Agent adapter conformance.

use crate::ConformanceReport;
use forge_agent::{
    AgentRunStatus, AgentStep, ApprovalDecision, MemoryAgentRunStore, PendingToolCall, TokenUsage,
    ToolSchema,
};
use forge_agent_rig::{RigAgentAdapter, RigModelGateway};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn tool(name: &str, hash: &str) -> ToolSchema {
    ToolSchema {
        name: name.into(),
        description: name.into(),
        parameters: json!({}),
        schema_hash: hash.into(),
    }
}

fn call(name: &str, hash: &str, requires_approval: bool) -> PendingToolCall {
    PendingToolCall {
        id: "c1".into(),
        name: name.into(),
        arguments: json!({}),
        schema_hash: hash.into(),
        requires_approval,
    }
}

/// Persistence, approval, usage, and tool-identity checks against Rig adapter.
pub async fn run_agent_conformance(adapter_name: &str) -> ConformanceReport {
    let mut report = ConformanceReport::new("agent", adapter_name);

    let model = Arc::new(RigModelGateway::new());
    model.push_tools(
        "tool",
        vec![call("echo", "echo-v1", true)],
        TokenUsage {
            input_tokens: 5,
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
        Arc::new(move |_| {
            hits_c.fetch_add(1, Ordering::SeqCst);
            "ok".into()
        }),
    );

    let store = MemoryAgentRunStore::new();
    let mut state = adapter.start(
        "conf-agent",
        "conv",
        "hello",
        vec![tool("echo", "echo-v1")],
    );
    let paused = adapter
        .drive_until_pause_or_done(&store, &mut state)
        .await;
    let pause_ok = matches!(paused, Ok(AgentStep::AwaitApproval { .. }));
    report.check("approval_pause", pause_ok, format!("{paused:?}"));

    let resumed = adapter
        .resume(&store, "conf-agent", &[tool("echo", "echo-v1")])
        .await;
    let resume_ok = resumed
        .as_ref()
        .is_ok_and(|s| s.status == AgentRunStatus::AwaitingApproval);
    report.check("durable_resume", resume_ok, format!("{resumed:?}"));

    if let Ok(mut state) = resumed {
        let done = adapter
            .approve_and_continue(&store, &mut state, "c1", ApprovalDecision::Approved)
            .await;
        report.check(
            "approve_and_finish",
            matches!(done, Ok(AgentStep::Done { .. })),
            format!("{done:?}"),
        );
        report.check(
            "usage_recorded",
            state.usage.total() >= 9,
            format!("usage={}", state.usage.total()),
        );
        report.check(
            "tool_executed_once",
            hits.load(Ordering::SeqCst) == 1,
            format!("hits={}", hits.load(Ordering::SeqCst)),
        );
        report.check(
            "stream_events",
            !adapter.stream_events().is_empty(),
            format!("events={}", adapter.stream_events().len()),
        );
    } else {
        report.check("approve_and_finish", false, "resume failed");
        report.check("usage_recorded", false, "resume failed");
        report.check("tool_executed_once", false, "resume failed");
        report.check("stream_events", false, "resume failed");
    }

    // Tool identity drift
    let model2 = Arc::new(RigModelGateway::new());
    model2.push_tools(
        "tool",
        vec![call("echo", "echo-v1", true)],
        TokenUsage::default(),
    );
    let mut adapter2 = RigAgentAdapter::new(model2);
    let store2 = MemoryAgentRunStore::new();
    let mut state2 = adapter2.start("conf-drift", "c", "x", vec![tool("echo", "echo-v1")]);
    let _ = adapter2
        .drive_until_pause_or_done(&store2, &mut state2)
        .await;
    let drift = adapter2
        .resume(
            &store2,
            "conf-drift",
            &[tool("echo", "echo-v2")],
        )
        .await;
    report.check(
        "tool_identity_drift",
        drift.is_err(),
        format!("{drift:?}"),
    );

    report
}
