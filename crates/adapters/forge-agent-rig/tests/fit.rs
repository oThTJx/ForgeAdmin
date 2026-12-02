//! Rig fit scenarios (Plan 05 Task 5).
//!
//! Assert which Forge Agent requirements round-trip through the documented Rig
//! stepping surface without provider objects in serialized state.

use forge_agent_rig::{
    evaluate_rig_fit, FitDecision, RigCapability, SpikeAgentRun, SpikeStep, SpikeToolCall,
};
use serde_json::json;

#[test]
fn fit_report_selects_wrap_rig_with_ledger() {
    let report = evaluate_rig_fit();
    assert!(report.run_state_mappable);
    assert!(report.approval_mappable);
    assert!(report.streaming_mappable);
    assert!(report.tracing_mappable);
    assert_eq!(report.decision, FitDecision::WrapRigWithLedger);
    assert!(
        report
            .blockers
            .iter()
            .any(|b| b.contains("ToolExecutionLedger") || b.contains("crash_window")),
        "ledger / crash-window blockers must be recorded"
    );
    assert!(!RigCapability::ToolExecutionLedger.supported());
}

#[test]
fn model_call_round_trips_without_provider_objects() {
    let mut run = SpikeAgentRun::new("summarize invoices");
    assert!(matches!(run.next_step(), SpikeStep::CallModel { turn: 1 }));

    run.model_response("ok", Vec::new(), 12).expect("model");
    let restored = run.round_trip_json().expect("serde");
    assert_eq!(restored.usage_tokens, 12);
    assert!(matches!(restored.next_step(), SpikeStep::Done));
    // Serialized run carries no model/client handles — only plain data.
    let raw = serde_json::to_value(&restored).unwrap();
    assert!(raw.get("provider").is_none());
    assert!(raw.get("model").is_none());
}

#[test]
fn tool_call_pause_and_resume_round_trips() {
    let mut run = SpikeAgentRun::new("transfer funds");
    run.model_response(
        "calling tool",
        vec![SpikeToolCall::new(
            "call_1",
            "transfer",
            r#"{"amount":500}"#,
        )],
        9,
    )
    .expect("model");

    assert!(matches!(
        run.next_step(),
        SpikeStep::CallTools { ref calls } if calls.len() == 1
    ));

    let paused = run.round_trip_json().expect("persist while awaiting tools");
    assert!(matches!(paused.next_step(), SpikeStep::CallTools { .. }));

    let mut resumed = paused;
    resumed
        .tool_results(vec![("call_1".into(), "transferred".into())])
        .expect("results");
    assert!(matches!(
        resumed.next_step(),
        SpikeStep::CallModel { turn: 2 }
    ));
}

#[test]
fn approval_pause_records_host_entry_and_survives_resume() {
    let mut run = SpikeAgentRun::new("needs approval");
    run.model_response(
        "tool",
        vec![SpikeToolCall::new("c1", "delete_user", "{}")],
        3,
    )
    .expect("model");
    run.append_entry(
        "forge.approval",
        json!({ "tool_call_id": "c1", "decision": "pending" }),
    );

    let mut resumed = run.round_trip_json().expect("serde");
    assert!(resumed
        .entries
        .iter()
        .any(|e| e.kind == "forge.approval"));

    // Deny path: answer with a tool result text, do not execute side effects.
    resumed
        .tool_results(vec![("c1".into(), "denied by reviewer".into())])
        .expect("deny");
    assert!(resumed
        .history
        .iter()
        .any(|m| m.role == "tool" && m.content.contains("denied")));
}

#[test]
fn cancellation_is_serializable() {
    let mut run = SpikeAgentRun::new("cancel me");
    run.cancel();
    let restored = run.round_trip_json().expect("serde");
    assert!(matches!(restored.next_step(), SpikeStep::Cancelled));
}

#[test]
fn usage_accumulates_across_model_turns() {
    let mut run = SpikeAgentRun::new("multi turn");
    run.model_response(
        "t1",
        vec![SpikeToolCall::new("a", "noop", "{}")],
        10,
    )
    .expect("t1");
    run.tool_results(vec![("a".into(), "ok".into())])
        .expect("tool");
    run.model_response("done", Vec::new(), 7).expect("t2");
    assert_eq!(run.usage_tokens, 17);
}

#[test]
fn capability_matrix_maps_rig_surface_to_forge_targets() {
    for cap in RigCapability::ALL {
        assert!(!cap.rig_surface().is_empty());
        assert!(!cap.forge_target().is_empty());
    }
    assert!(RigCapability::SerializableRunState.supported());
    assert!(RigCapability::DurableApprovalPause.supported());
    assert!(RigCapability::StreamingRunner.supported());
    assert!(RigCapability::TraceHooks.supported());
}
