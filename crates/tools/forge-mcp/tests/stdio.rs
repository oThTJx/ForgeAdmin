//! MCP stdio / library contract for the four frozen Admin meta tools.

use forge_admin_runtime::{
    AdminPrincipal, AuditSink, MemoryNotesStore, PermissionPolicy, MAX_LIST_PAGE_SIZE,
};
use forge_kernel::core::AttrMap;
use forge_mcp::{encode_message, handle_rpc, try_decode_message, FixtureServer, HttpMcpProxy};
use serde_json::json;
use std::process::{Command, Stdio};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[tokio::test]
async fn tools_list_exposes_exactly_four_frozen_names() {
    let server = FixtureServer::notes("admin", &["notes.access", "notes.scope.all"]);
    let listed = server.tools_list();
    let tools = listed["tools"].as_array().expect("tools array");
    assert_eq!(tools.len(), 4);
    let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    assert_eq!(
        names,
        [
            "admin.list_resources",
            "admin.describe_resource",
            "admin.query_records",
            "admin.get_record"
        ]
    );
    assert!(names.contains(&"admin.query_records"));
}

#[tokio::test]
async fn unauthorized_query_fails_closed_and_writes_audit() {
    // Actor lacks notes.access (and orders.access) — query must fail closed.
    let server = FixtureServer::notes("bob", &["other.thing"]);
    let err = server
        .tools_call("admin.query_records", json!({ "resource": "notes" }))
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
    assert!(
        resp.get("error").is_some(),
        "expected JSON-RPC error: {resp}"
    );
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
    assert!(!body["items"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn query_records_honors_page_q_and_hides_fields() {
    let store = Arc::new(MemoryNotesStore::new());
    for i in 1..=12 {
        store.insert_with_attrs(
            format!("n{i}"),
            "alice",
            if i == 7 {
                "needle-hit"
            } else {
                "other note"
            },
            false,
            &[("tenant_id", "tenant-a")],
        );
    }
    store.insert_with_attrs(
        "tb",
        "bob",
        "tenant b note",
        false,
        &[("tenant_id", "tenant-b")],
    );
    let mut server = FixtureServer::from_notes_runtime(
        store,
        "alice",
        &["notes.access"],
        PermissionPolicy::new().enforce_tenant("tenant_id"),
    );
    server.actor = AdminPrincipal::new("alice", ["notes.access"]).with_attrs(
        AttrMap::new()
            .set("data_scope", "all")
            .set("tenant", "tenant-a"),
    );

    let listed = server.tools_list();
    let query_tool = listed["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "admin.query_records")
        .expect("query tool");
    assert_eq!(
        query_tool["inputSchema"]["properties"]["page_size"]["maximum"],
        MAX_LIST_PAGE_SIZE
    );

    let out = server
        .tools_call(
            "admin.query_records",
            json!({
                "resource": "notes",
                "page": 2,
                "page_size": 5,
            }),
        )
        .await
        .expect("paged query");
    let body: serde_json::Value =
        serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(body["items"].as_array().unwrap().len(), 5);
    assert_eq!(body["total"], 12, "tenant-b row must be excluded");

    let out = server
        .tools_call(
            "admin.query_records",
            json!({ "resource": "notes", "q": "needle" }),
        )
        .await
        .expect("search");
    let body: serde_json::Value =
        serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(body["items"].as_array().unwrap().len(), 1);
    assert_eq!(body["items"][0]["id"], "n7");

    let out = server
        .tools_call(
            "admin.get_record",
            json!({ "resource": "notes", "id": "n1" }),
        )
        .await
        .expect("get");
    let body: serde_json::Value =
        serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap();
    assert!(body["data"].get("vault_hint").is_none());
    assert!(body["data"].get("title").is_some());

    let tenant_b = AdminPrincipal::new("bob", ["notes.access"]).with_attrs(
        AttrMap::new()
            .set("data_scope", "all")
            .set("tenant", "tenant-b"),
    );
    let out = server
        .tools_call_with(
            &tenant_b,
            "admin.query_records",
            json!({ "resource": "notes" }),
            None,
            None,
        )
        .await
        .expect("tenant-b query");
    let body: serde_json::Value =
        serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(body["total"], 1);
    assert_eq!(body["items"][0]["id"], "tb");
    assert!(
        body["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["id"] != "n1"),
        "tenant-b must not see tenant-a rows"
    );
}

#[tokio::test]
async fn resource_list_and_describe_are_policy_filtered() {
    let server = FixtureServer::notes("alice", &["notes.access", "notes.read", "notes.scope.all"]);
    let listed = server
        .tools_call("admin.list_resources", json!({}))
        .await
        .expect("list");
    let text = listed["content"][0]["text"].as_str().expect("text");
    let body: serde_json::Value = serde_json::from_str(text).expect("json");
    let ids: Vec<&str> = body["resources"]
        .as_array()
        .expect("resources")
        .iter()
        .filter_map(|r| r["id"].as_str())
        .collect();
    assert_eq!(ids, ["notes"]);

    let err = server
        .tools_call("admin.describe_resource", json!({"resource":"orders"}))
        .await
        .expect_err("orders must be hidden");
    assert!(err.message.contains("unknown resource"), "{err:?}");
}

#[test]
fn database_url_without_fixture_fails_closed() {
    let output = Command::new(env!("CARGO_BIN_EXE_forge-mcp"))
        .args(["--actor", "u1"])
        .env("FORGE_DATABASE_URL", "postgres://example/test")
        .stdin(Stdio::null())
        .output()
        .expect("run forge-mcp");
    assert!(
        !output.status.success(),
        "must not silently use fixture mode"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("not wired") || stderr.contains("--fixture"),
        "{stderr}"
    );
}

#[tokio::test]
async fn host_mode_forwards_json_rpc_with_bearer_session() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
    let addr = listener.local_addr().expect("addr");
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let mut request = vec![0u8; 8192];
        let read = socket.read(&mut request).await.expect("read");
        let request = String::from_utf8_lossy(&request[..read]).to_ascii_lowercase();
        assert!(request.contains("authorization: bearer test-session"));
        let body = r#"{"jsonrpc":"2.0","id":7,"result":{"tools":[]}}"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        socket.write_all(response.as_bytes()).await.expect("write");
    });

    let proxy = HttpMcpProxy::new(format!("http://{addr}/mcp"), "test-session").expect("proxy");
    let response = proxy
        .request(json!({"jsonrpc":"2.0","id":7,"method":"tools/list","params":{}}))
        .await
        .expect("proxy request");
    assert_eq!(response["id"], 7);
    assert!(response["result"]["tools"].is_array());
    server.await.expect("server");
}
