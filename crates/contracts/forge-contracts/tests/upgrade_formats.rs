//! Previous-format fixtures for Agent run state and Admin schema (Plan 06 Task 6).

use forge_contracts::admin::{AdminResourceSpec, ADMIN_SPEC_VERSION};
use forge_contracts::agent::{AgentContractError, AgentRunState, AGENT_RUN_FORMAT};

#[test]
fn agent_current_format_round_trips() {
    let state = AgentRunState::new("r1", "c1", "hi", Vec::new());
    let bytes = state.to_json().expect("ser");
    let restored = AgentRunState::from_json(&bytes).expect("de");
    assert_eq!(restored.format_version, AGENT_RUN_FORMAT);
    assert_eq!(restored.run_id, "r1");
}

#[test]
fn agent_unknown_major_format_is_rejected() {
    let mut value = serde_json::json!({
        "format_version": 999,
        "run_id": "r1",
        "conversation_id": "c1",
        "status": "awaiting_model",
        "turn": 0,
        "input": "x",
        "messages": [],
        "usage": { "input_tokens": 0, "output_tokens": 0 },
        "pending_tool_calls": [],
        "approval_state": { "entries": {} },
        "tool_execution_ledger": { "records": {} },
        "guardrail_results": [],
        "trace_context": { "trace_id": "00", "span_id": "00", "sampled": false },
        "metadata": {},
        "tools": []
    });
    // Ensure we only assert version gate even if other fields drift.
    value["format_version"] = serde_json::json!(999);
    let bytes = serde_json::to_vec(&value).unwrap();
    match AgentRunState::from_json(&bytes) {
        Err(AgentContractError::UnknownFormatVersion(999)) => {}
        other => panic!("expected UnknownFormatVersion(999), got {other:?}"),
    }
}

#[test]
fn agent_v2_missing_additive_fields_defaults_and_resumes() {
    // Sparse v2 envelopes may omit system / history_len / run_deadline / tool_calls_used.
    let state = AgentRunState::new("r-v2-sparse", "c1", "hi", Vec::new());
    let mut value: serde_json::Value =
        serde_json::from_slice(&state.to_json().expect("ser")).expect("json");
    for key in [
        "system",
        "history_len",
        "run_deadline_unix",
        "tool_calls_used",
        "store_version",
    ] {
        value.as_object_mut().expect("object").remove(key);
    }
    let bytes = serde_json::to_vec(&value).unwrap();
    let restored = AgentRunState::from_json(&bytes).expect("additive defaults");
    assert_eq!(restored.format_version, AGENT_RUN_FORMAT);
    assert!(restored.system.is_none());
    assert_eq!(restored.history_len, 0);
    assert!(restored.run_deadline_unix.is_none());
    assert_eq!(restored.tool_calls_used, 0);
    assert_eq!(restored.store_version, 0);
    assert_eq!(restored.run_id, "r-v2-sparse");
}

#[test]
fn admin_spec_version_is_stable_v1() {
    assert_eq!(ADMIN_SPEC_VERSION, 1);
    let spec = AdminResourceSpec::new("notes", "notes.access");
    assert_eq!(spec.version, ADMIN_SPEC_VERSION);
    let json = serde_json::to_value(&spec).expect("ser");
    assert_eq!(json["version"], 1);
}
