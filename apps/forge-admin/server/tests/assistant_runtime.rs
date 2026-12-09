//! Provider-free assistant runtime cutover proofs (Task 12).
#![cfg(feature = "module-assistant")]

use forge_admin_server::openapi::document_host_ops;
use forge_web_axum::{OpenApiBuilder, OpenApiInfo};

#[test]
fn openapi_exposes_turn_routes_not_legacy_chat() {
    let docs = document_host_ops(
        OpenApiBuilder::new(OpenApiInfo::new("forge-admin", "0.1.0")),
        true,
    );
    let documented = docs.documented_routes();
    let keys = documented.routes();
    assert!(
        keys.contains_key("POST /admin/assistant/conversations/{conversation_id}/turns"),
        "missing turn route: {:?}",
        keys.keys().collect::<Vec<_>>()
    );
    assert!(
        !keys.contains_key("POST /admin/assistant/chat"),
        "legacy chat route must stay deleted"
    );
    assert!(
        keys.contains_key("POST /assistant/conversations/{conversation_id}/turns"),
        "missing customer turn route"
    );
    assert!(
        !keys.contains_key("POST /assistant/chat"),
        "legacy customer chat must stay deleted"
    );
}

#[test]
fn runtime_matrix_fixture_lists_required_cases() {
    let raw = include_str!("../../../../scripts/ai-eval/fixtures/assistant-runtime.json");
    let doc: serde_json::Value = serde_json::from_str(raw).expect("runtime fixture json");
    assert_eq!(doc["suite"], "assistant-runtime");
    assert_eq!(doc["provider_free"], true);
    let cases = doc["cases"].as_array().expect("cases");
    let ids: Vec<&str> = cases.iter().filter_map(|c| c["id"].as_str()).collect();
    for required in [
        "write-approval",
        "cross-tenant-resume",
        "stream-gateway-admission",
        "lease-single-owner",
        "page-context-does-not-grant-access",
        "customer-tool-isolation",
    ] {
        assert!(ids.contains(&required), "runtime matrix missing {required}");
    }
    assert!(
        cases.len() >= 40,
        "expected full matrix, got {}",
        cases.len()
    );
}

#[test]
fn runtime_matrix_smoke_cases_are_listed() {
    // Executable subset backed by forge-assistant `matrix_case_*` turn tests.
    let raw = include_str!("../../../../scripts/ai-eval/fixtures/assistant-runtime.json");
    let doc: serde_json::Value = serde_json::from_str(raw).expect("runtime fixture json");
    let ids: Vec<&str> = doc["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .filter_map(|c| c["id"].as_str())
        .collect();
    for smoke in [
        "simple-count",
        "parallel-three-calls",
        "sequential-followup",
        "write-approval",
        "reject-write",
        "destructive-self-approval-denied",
        "destructive-independent-review",
        "page-context-does-not-grant-access",
        "audit-pre-call-failure",
        "sse-watermark-gap-fill",
        "cancel-mid-run",
        "mixed-batch-approval",
        "customer-tool-isolation",
    ] {
        assert!(
            ids.contains(&smoke),
            "smoke case missing from matrix: {smoke}"
        );
    }
}
