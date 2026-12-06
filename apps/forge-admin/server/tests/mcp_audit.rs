//! Task 28: MCP allowlist + recent call audit via Admin API.

#![cfg(feature = "mcp-http")]

use forge_admin_server::http::{mcp_audit, mcp_http, mcp_tools, McpHttpGateway};
use forge_auth::{
    shared_auth, AuthGateway, AuthService, AuthSessionMiddleware, MemorySessionStore,
    MemoryUserDirectory, UserAccount, UserStatus, SESSION_COOKIE_NAME,
};
use forge_kernel::core::AttrMap;
use forge_kernel::di::ContainerBuilder;
use forge_mcp::FixtureServer;
use forge_web::{HandlerFn, HandlerFnBody, Method, OriginPolicy, Router};
use forge_web_axum::{serve_with_shutdown, ForgeAxumState};
use http::{header, StatusCode};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::net::TcpListener;

async fn free_addr() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    addr
}

async fn boot(
    permissions: Vec<String>,
) -> (SocketAddr, String, tokio::task::JoinHandle<()>) {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let svc = AuthService::new(users.clone(), sessions);
    let password = svc.hash_password("secret123").unwrap();
    users
        .upsert(UserAccount {
            id: "u1".into(),
            username: "alice".into(),
            password,
            status: UserStatus::Active,
            permissions,
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "en-US".into(),
        })
        .await
        .unwrap();
    let auth = shared_auth(svc);
    let sid = auth.login("alice", "secret123").await.unwrap().session_id;

    let server = FixtureServer::notes(
        "alice",
        &[
            "notes.access",
            "notes.view",
            "notes.list",
            "orders.access",
            "orders.view",
            "orders.list",
        ],
    );
    let gateway = McpHttpGateway::new(server);
    let mut b = ContainerBuilder::new();
    b.bind::<dyn AuthGateway>(move || Ok(auth.clone())).unwrap();
    b.singleton::<McpHttpGateway>(move || Ok(gateway.clone()))
        .unwrap();
    b.singleton::<Arc<OriginPolicy>>(|| Ok(Arc::new(OriginPolicy::same_origin())))
        .unwrap();
    let container = b.build().unwrap();

    let router = Router::new()
        .layer(Arc::new(AuthSessionMiddleware::required()))
        .named(
            "host.mcp",
            Method::POST,
            "/mcp",
            HandlerFnBody::new(mcp_http),
        )
        .named(
            "host.mcp.tools",
            Method::GET,
            "/admin/mcp/tools",
            HandlerFn::new(mcp_tools),
        )
        .named(
            "host.mcp.audit",
            Method::GET,
            "/admin/mcp/audit",
            HandlerFn::new(mcp_audit),
        );
    let addr = free_addr().await;
    let state = ForgeAxumState::new(container, router);
    let handle = tokio::spawn(async move {
        serve_with_shutdown(addr, state, async {
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        })
        .await
        .ok();
    });
    tokio::time::sleep(std::time::Duration::from_millis(40)).await;
    (addr, sid, handle)
}

async fn get(addr: SocketAddr, sid: &str, path: &str) -> (StatusCode, Value) {
    let resp = reqwest::Client::new()
        .get(format!("http://{addr}{path}"))
        .header(header::COOKIE, format!("{SESSION_COOKIE_NAME}={sid}"))
        .send()
        .await
        .unwrap();
    let status = resp.status();
    let v = resp.json::<Value>().await.unwrap_or(json!({}));
    (status, v)
}

async fn post_mcp(addr: SocketAddr, sid: &str, body: Value) -> (StatusCode, Value) {
    let resp = reqwest::Client::new()
        .post(format!("http://{addr}/mcp"))
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::COOKIE, format!("{SESSION_COOKIE_NAME}={sid}"))
        .header(header::ORIGIN, format!("http://{addr}"))
        .header(header::HOST, addr.to_string())
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = resp.status();
    let v = resp.json::<Value>().await.unwrap_or(json!({}));
    (status, v)
}

#[tokio::test]
async fn tools_expose_allowlist() {
    let (addr, sid, handle) = boot(vec!["mcp.view".into(), "notes.list".into()]).await;
    let (status, body) = get(addr, &sid, "/admin/mcp/tools").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let allow = body["allowlist"].as_array().unwrap();
    assert!(allow.iter().any(|t| t == "admin.list_resources"));
    assert!(allow.iter().any(|t| t == "admin.query_records"));
    let tools = body["tools"].as_array().unwrap();
    assert!(!tools.is_empty());
    handle.abort();
}

#[tokio::test]
async fn tool_call_writes_audit_row() {
    let (addr, sid, handle) = boot(vec![
        "mcp.view".into(),
        "notes.access".into(),
        "notes.view".into(),
        "notes.list".into(),
        "orders.access".into(),
        "orders.view".into(),
        "orders.list".into(),
    ])
    .await;

    let (s1, call) = post_mcp(
        addr,
        &sid,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "admin.list_resources",
                "arguments": {}
            }
        }),
    )
    .await;
    assert_eq!(s1, StatusCode::OK, "{call}");
    assert!(call.get("result").is_some(), "{call}");

    let (s2, audit) = get(addr, &sid, "/admin/mcp/audit?limit=10").await;
    assert_eq!(s2, StatusCode::OK, "{audit}");
    let rows = audit["data"].as_array().unwrap();
    assert!(
        rows.iter().any(|r| {
            r["tool"] == "admin.list_resources" && r["decision"] == "allow"
        }),
        "missing audit row: {audit}"
    );
    handle.abort();
}

#[tokio::test]
async fn unknown_tool_denied_and_audited() {
    let (addr, sid, handle) = boot(vec!["mcp.view".into()]).await;
    let (s1, call) = post_mcp(
        addr,
        &sid,
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "admin.delete_everything",
                "arguments": {}
            }
        }),
    )
    .await;
    assert_eq!(s1, StatusCode::OK, "{call}");
    assert!(call.get("error").is_some(), "{call}");

    let (_s2, audit) = get(addr, &sid, "/admin/mcp/audit?limit=10").await;
    let rows = audit["data"].as_array().unwrap();
    assert!(
        rows.iter().any(|r| {
            r["tool"] == "admin.delete_everything" && r["decision"] == "deny_unknown_tool"
        }),
        "missing deny audit: {audit}"
    );
    handle.abort();
}

#[tokio::test]
async fn mcp_view_required() {
    let (addr, sid, handle) = boot(vec!["notes.list".into()]).await;
    let (status, body) = get(addr, &sid, "/admin/mcp/tools").await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    handle.abort();
}
