//! HTTP MCP transport (Plan 3B Task 8) — feature `mcp-http`.

#![cfg(feature = "mcp-http")]

use forge_admin_runtime::{
    AdminPrincipal, AdminResourceSpec, AdminRuntime, MemoryAuditLog, MemoryJsonStore,
    PermissionPolicy, MCP_ADMIN_TOOL_NAMES,
};
use forge_admin_server::http::{mcp_http, McpHttpGateway};
use forge_auth::{
    shared_auth, AuthGateway, AuthService, AuthSessionMiddleware, MemorySessionStore,
    MemoryUserDirectory, UserAccount, UserStatus, SESSION_COOKIE_NAME,
};
use forge_kernel::core::AttrMap;
use forge_kernel::di::ContainerBuilder;
use forge_mcp::FixtureServer;
use forge_web::{HandlerFnBody, Method, OriginPolicy, Router};
use forge_web_axum::{serve_with_shutdown, ForgeAxumState};
use http::{header, StatusCode};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;

fn mcp_router() -> Router {
    Router::new()
        .layer(Arc::new(AuthSessionMiddleware::required()))
        .named(
            "host.mcp",
            Method::POST,
            "/mcp",
            HandlerFnBody::new(mcp_http),
        )
}

async fn free_addr() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    addr
}

async fn container_with_user(
    permissions: Vec<String>,
) -> (forge_kernel::di::Container, String, Arc<FixtureServer>) {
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
            locale: "zh-CN".into(),
        })
        .await
        .unwrap();
    let auth = shared_auth(svc);
    let session = auth.login("alice", "secret123").await.unwrap();

    let fixture = FixtureServer::notes(
        "u1",
        &["notes.read", "notes.access", "orders.read", "orders.access"],
    );
    let gateway = McpHttpGateway::new(FixtureServer::notes(
        "u1",
        &["notes.read", "notes.access", "orders.read", "orders.access"],
    ));
    // Keep a handle on the same tool set for assertions.
    let server = gateway.server.clone();
    let _ = fixture;

    let mut b = ContainerBuilder::new();
    b.bind::<dyn AuthGateway>(move || Ok(auth.clone())).unwrap();
    b.singleton::<Arc<OriginPolicy>>(|| Ok(Arc::new(OriginPolicy::same_origin())))
        .unwrap();
    b.singleton::<McpHttpGateway>(move || Ok(gateway.clone()))
        .unwrap();
    (b.build().unwrap(), session.session_id, server)
}

async fn post_mcp(addr: SocketAddr, cookie: Option<&str>, body: Value) -> (StatusCode, Value) {
    let client = reqwest::Client::new();
    let mut req = client
        .post(format!("http://{addr}/mcp"))
        .header(header::ORIGIN, format!("http://{addr}"))
        .header(header::HOST, addr.to_string())
        .header(header::CONTENT_TYPE, "application/json")
        .json(&body);
    if let Some(c) = cookie {
        req = req.header(header::COOKIE, format!("{SESSION_COOKIE_NAME}={c}"));
    }
    let resp = req.send().await.expect("http");
    let status = StatusCode::from_u16(resp.status().as_u16()).unwrap();
    let v: Value = resp.json().await.unwrap_or(json!({}));
    (status, v)
}

#[tokio::test]
async fn tools_list_matches_stdio_set() {
    let (container, token, server) = container_with_user(vec!["*".into()]).await;
    let addr = free_addr().await;
    let state = ForgeAxumState::new(container, mcp_router());
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let serve = tokio::spawn(async move {
        serve_with_shutdown(addr, state, async move {
            let _ = shutdown_rx.await;
        })
        .await
    });
    tokio::time::sleep(Duration::from_millis(40)).await;

    let (status, body) = post_mcp(
        addr,
        Some(&token),
        json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let names: Vec<String> = body["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();
    let expected: Vec<String> = MCP_ADMIN_TOOL_NAMES
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    assert_eq!(names, expected);
    let stdio = server.tools_list();
    assert_eq!(
        body["result"]["tools"].as_array().unwrap().len(),
        stdio["tools"].as_array().unwrap().len()
    );

    let _ = shutdown_tx.send(());
    let _ = serve.await;
}

#[tokio::test]
async fn missing_session_returns_401() {
    let (container, _, _) = container_with_user(vec!["*".into()]).await;
    let addr = free_addr().await;
    let state = ForgeAxumState::new(container, mcp_router());
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let serve = tokio::spawn(async move {
        serve_with_shutdown(addr, state, async move {
            let _ = shutdown_rx.await;
        })
        .await
    });
    tokio::time::sleep(Duration::from_millis(40)).await;

    let client = reqwest::Client::new();
    let resp = client
        .post(format!("http://{addr}/mcp"))
        .header(header::ORIGIN, format!("http://{addr}"))
        .header(header::CONTENT_TYPE, "application/json")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    let _ = shutdown_tx.send(());
    let _ = serve.await;
}

#[tokio::test]
async fn read_blocked_actor_gets_jsonrpc_error_without_data() {
    let (container, token, _) = container_with_user(vec!["orders.access".into()]).await;
    let addr = free_addr().await;
    let state = ForgeAxumState::new(container, mcp_router());
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let serve = tokio::spawn(async move {
        serve_with_shutdown(addr, state, async move {
            let _ = shutdown_rx.await;
        })
        .await
    });
    tokio::time::sleep(Duration::from_millis(40)).await;

    let (status, body) = post_mcp(
        addr,
        Some(&token),
        json!({
            "jsonrpc":"2.0",
            "id":2,
            "method":"tools/call",
            "params":{
                "name":"admin.query_records",
                "arguments":{"resource":"notes"}
            }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.get("error").is_some(), "{body}");
    let msg = body["error"]["message"].as_str().unwrap_or("");
    assert!(msg.contains("forbidden") || msg.contains("deny"), "{body}");
    let text = body.to_string();
    assert!(
        !text.contains("Alice note"),
        "must not leak note body: {text}"
    );

    let _ = shutdown_tx.send(());
    let _ = serve.await;
}

#[tokio::test]
async fn admin_backed_mcp_queries_registered_runtime_resource() {
    let widgets = AdminResourceSpec::new("widgets", "widgets.access").text_fields(["name"]);
    let store = Arc::new(MemoryJsonStore::new());
    store.insert_json("w1", json!({"name":"real-widget"}));
    let mut runtime = AdminRuntime::new(PermissionPolicy::new());
    runtime.register(widgets, store).expect("register widgets");
    let audit = Arc::new(MemoryAuditLog::default());
    let gateway = McpHttpGateway::from_admin(Arc::new(runtime), audit);
    let actor = AdminPrincipal::new(
        "u1",
        ["widgets.access", "widgets.read", "widgets.scope.all"],
    );
    let result = gateway
        .server
        .tools_call_with(
            &actor,
            "admin.query_records",
            json!({"resource":"widgets"}),
            None,
            None,
        )
        .await
        .expect("query widgets");
    assert!(result.to_string().contains("real-widget"), "{result}");

    // Stored placeholder actor is deny-all; product paths must pass the session principal.
    let denied = gateway
        .server
        .tools_call("admin.query_records", json!({"resource":"widgets"}))
        .await
        .expect_err("mcp-unbound placeholder must not grant access");
    assert!(
        denied.message.contains("forbidden")
            || denied.message.contains("deny")
            || denied.code == -32001,
        "got {:?}",
        denied
    );
}
