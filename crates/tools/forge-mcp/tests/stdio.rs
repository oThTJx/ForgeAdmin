//! MCP stdio / library contract for the four frozen Admin meta tools.

use forge_admin_runtime::AuditSink;
use forge_mcp::{encode_message, handle_rpc, try_decode_message, FixtureServer};
use serde_json::json;

#[tokio::test]
async fn tools_list_exposes_exactly_four_frozen_names() {
    let server = FixtureServer::notes("admin", &["notes.access", "notes.scope.all"]);
    let listed = server.tools_list();
    let tools = listed["tools"].as_array().expect("tools array");
    assert_eq!(tools.len(), 4);
    let names: Vec<&str> = tools
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert_eq!(
        names,
        [
            "admin.list_resources",
            "admin.describe_resource",
            "admin.query_records",
            "admin.get_record"
        ]
    );
    assert!(names.iter().any(|n| *n == "admin.query_records"));
}

#[tokio::test]
async fn unauthorized_query_fails_closed_and_writes_audit() {
    // Actor lacks notes.access (and orders.access) — query must fail closed.
    let server = FixtureServer::notes("bob", &["other.thing"]);
    let err = server
        .tools_call(
            "admin.query_records",
            json!({ "resource": "notes" }),
        )
        .await
        .expect_err("must deny notes without notes.access");
    assert!(
        err.message.contains("forbidden") || err.code == -32001,
        "got {:?}",
        err
    );

    // Also deny via JSON-RPC envelope (plan: resource=orders without permission).
    let server_orders = FixtureServer::notes("bob", &["other.thing"]);
    let resp = handle_rpc(
        &server_orders,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "admin.query_records",
                "arguments": { "resource": "orders" }
            }
        }),
    )
    .await
    .expect("rpc response");
    assert!(resp.get("error").is_some(), "expected JSON-RPC error: {resp}");
    assert!(resp.get("result").is_none());

    let recent = server.audit.list_recent(10).await;
    assert!(
        recent.iter().any(|e| {
            e.action == "mcp.tool_call"
                && e.after
                    .as_ref()
                    .and_then(|v| v.get("decision"))
                    .and_then(|d| d.as_str())
                    == Some("deny")
        }),
        "expected deny audit row, got {recent:?}"
    );
    // No record payload leaked in the RPC error.
    let err_obj = resp.get("error").unwrap();
    assert!(err_obj.get("data").is_none() || err_obj["data"].get("items").is_none());
}

#[tokio::test]
async fn content_length_framing_roundtrip() {
    let msg = json!({"jsonrpc":"2.0","id":7,"method":"ping","params":{}});
    let framed = encode_message(&msg);
    let (decoded, consumed) = try_decode_message(&framed)
        .expect("decode")
        .expect("complete frame");
    assert_eq!(consumed, framed.len());
    assert_eq!(decoded["id"], 7);
}

#[tokio::test]
async fn allowed_notes_query_returns_items() {
    let server = FixtureServer::notes("alice", &["notes.access", "notes.scope.all"]);
    let out = server
        .tools_call("admin.query_records", json!({ "resource": "notes" }))
        .await
        .expect("query");
    let text = out["content"][0]["text"].as_str().expect("text");
    let body: serde_json::Value = serde_json::from_str(text).expect("json body");
    assert!(body["items"].as_array().unwrap().len() >= 1);
}
