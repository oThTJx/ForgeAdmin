//! HTTP MCP transport (Plan 3B Task 8) — feature `mcp-http`.

#![cfg(feature = "mcp-http")]

use axum::Router;
use forge_admin_runtime::MCP_ADMIN_TOOL_NAMES;
use forge_admin_server::http::mcp::{protected_routes, McpHttpState};
use forge_admin_server::http::McpHttpGateway;
use forge_auth::{
    auth_session_required, shared_auth, AuthService, MemorySessionStore, MemoryUserDirectory,
    UserAccount, UserStatus, SESSION_COOKIE_NAME,
};
use forge_kernel::core::AttrMap;
use forge_mcp::FixtureServer;
use forge_web_axum::{serve_with_shutdown, OriginPolicy};
use http::{header, StatusCode};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;

async fn free_addr() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    addr
}

async fn auth_and_gateway(
    permissions: Vec<String>,
) -> (
    forge_auth::SharedAuth,
    String,
    McpHttpGateway,
    Arc<FixtureServer>,
) {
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

            is_platform_admin: false,
        })
        .await
        .unwrap();
    let auth = shared_auth(svc);
    let session = auth.login("alice", "secret123").await.unwrap();
    let gateway = McpHttpGateway::new(FixtureServer::notes(
        "u1",
        &["notes.read", "notes.access", "orders.read", "orders.access"],
    ));
    let server = gateway.server.clone();
    (auth, session.session_id, gateway, server)
}

fn app(auth: forge_auth::SharedAuth, gateway: McpHttpGateway) -> Router {
    let mounted = protected_routes(McpHttpState {
        gateway,
        policy: Arc::new(OriginPolicy::same_origin()),
    });
    Router::new()
        .merge(mounted.router)
        .layer(auth_session_required(auth))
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
    let (auth, token, gateway, server) = auth_and_gateway(vec!["*".into()]).await;
    let addr = free_addr().await;
    let router = app(auth, gateway);
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let serve = tokio::spawn(async move {
        serve_with_shutdown(addr, router, async move {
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
        body["result"]["tools"], stdio["tools"],
        "HTTP tools/list must match FixtureServer::tools_list"
    );

    let _ = shutdown_tx.send(());
    let _ = serve.await;
}

#[tokio::test]
async fn missing_session_is_unauthorized() {
    let (auth, _token, gateway, _) = auth_and_gateway(vec!["*".into()]).await;
    let addr = free_addr().await;
    let router = app(auth, gateway);
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let serve = tokio::spawn(async move {
        serve_with_shutdown(addr, router, async move {
            let _ = shutdown_rx.await;
        })
        .await
    });
    tokio::time::sleep(Duration::from_millis(40)).await;

    let (status, _) = post_mcp(
        addr,
        None,
        json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let _ = shutdown_tx.send(());
    let _ = serve.await;
}

#[tokio::test]
async fn cross_origin_is_forbidden() {
    let (auth, token, gateway, _) = auth_and_gateway(vec!["*".into()]).await;
    let addr = free_addr().await;
    let router = app(auth, gateway);
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let serve = tokio::spawn(async move {
        serve_with_shutdown(addr, router, async move {
            let _ = shutdown_rx.await;
        })
        .await
    });
    tokio::time::sleep(Duration::from_millis(40)).await;

    let client = reqwest::Client::new();
    let resp = client
        .post(format!("http://{addr}/mcp"))
        .header(header::ORIGIN, "https://evil.example")
        .header(header::HOST, addr.to_string())
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::COOKIE, format!("{SESSION_COOKIE_NAME}={token}"))
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}))
        .send()
        .await
        .expect("http");
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);

    let _ = shutdown_tx.send(());
    let _ = serve.await;
}
