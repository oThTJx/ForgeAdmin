//! Operator assistant HTTP auth/availability (Task 10 routes).

use axum::Router;
use forge_assistant::load_profiles_from_toml;
use forge_auth::{
    auth_session_required, shared_auth, AuthService, MemorySessionStore, MemoryUserDirectory,
    UserAccount, UserStatus, SESSION_COOKIE_NAME,
};
use forge_kernel::core::AttrMap;
use forge_module_assistant::{
    operator_routes, AssistantRuntimeSlot, AssistantRuntimeState, OperatorRuntimeState,
};
use forge_web_axum::serve_with_shutdown;
use http::{header, StatusCode};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::net::TcpListener;

mod support;

async fn free_addr() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    addr
}

struct Fixture {
    addr: SocketAddr,
    sid: String,
    _handle: tokio::task::JoinHandle<()>,
}

async fn boot(permissions: Vec<String>) -> Fixture {
    let profile = load_profiles_from_toml(
        r#"
name = "admin"
bundles = ["base"]
[assistant.operator]
instructions = "ops"
tools = []
[assistant.operator.escalation]
max_turns = 20
handoff_queue = "ops"
"#,
    )
    .unwrap()
    .into_iter()
    .next()
    .unwrap();
    let slot = AssistantRuntimeSlot::from_ready(
        AssistantRuntimeState {
            operator: OperatorRuntimeState {
                turns: support::turns(),
                profile,
                invocations: None,
            },
            customer: None,
            kb: None,
        },
        None,
        false,
    );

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
        
            is_platform_admin: false,})
        .await
        .unwrap();
    let auth = shared_auth(svc);
    let sid = auth.login("alice", "secret123").await.unwrap().session_id;
    let mounted = operator_routes(slot);
    let router = Router::new()
        .merge(mounted.router)
        .layer(auth_session_required(auth));
    let addr = free_addr().await;
    let handle = tokio::spawn(async move {
        serve_with_shutdown(addr, router, async {
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        })
        .await
        .ok();
    });
    tokio::time::sleep(std::time::Duration::from_millis(40)).await;
    Fixture {
        addr,
        sid,
        _handle: handle,
    }
}

async fn post_turn(fx: &Fixture, cookie: Option<&str>, body: Value) -> (StatusCode, Value) {
    let client = reqwest::Client::new();
    let mut req = client
        .post(format!(
            "http://{}/admin/assistant/conversations/c1/turns",
            fx.addr
        ))
        .header(header::CONTENT_TYPE, "application/json")
        .json(&body);
    if let Some(c) = cookie {
        req = req.header(header::COOKIE, format!("{SESSION_COOKIE_NAME}={c}"));
    }
    let resp = req.send().await.expect("send");
    let status = resp.status();
    let v = resp.json::<Value>().await.unwrap_or(json!({}));
    (status, v)
}

#[tokio::test]
async fn unauthenticated_turn_is_401() {
    let fx = boot(vec!["assistant.chat".into()]).await;
    let (status, _) = post_turn(&fx, None, json!({"message": "hi"})).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn without_assistant_chat_permission_returns_403() {
    let fx = boot(vec!["payment.refund".into()]).await;
    let (status, body) = post_turn(&fx, Some(&fx.sid), json!({"message": "hi"})).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
}

#[tokio::test]
async fn star_permission_grants_assistant_chat() {
    let fx = boot(vec!["*".into()]).await;
    let (status, body) = post_turn(&fx, Some(&fx.sid), json!({"message": "hi"})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["conversation_id"], "c1");
    assert!(body["run_id"].as_str().is_some());
}

#[tokio::test]
async fn uninitialized_slot_returns_503() {
    let operator_value = toml::Value::Table(toml::toml! {
        [operator]
        instructions = "ops"
    });
    let slot = AssistantRuntimeSlot::new(Some(operator_value), None, false).unwrap();
    assert!(slot.get().is_none());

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
            permissions: vec!["assistant.chat".into()],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "zh-CN".into(),
        
            is_platform_admin: false,})
        .await
        .unwrap();
    let auth = shared_auth(svc);
    let sid = auth.login("alice", "secret123").await.unwrap().session_id;
    let mounted = operator_routes(slot);
    let router = Router::new()
        .merge(mounted.router)
        .layer(auth_session_required(auth));
    let addr = free_addr().await;
    let _handle = tokio::spawn(async move {
        serve_with_shutdown(addr, router, async {
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        })
        .await
        .ok();
    });
    tokio::time::sleep(std::time::Duration::from_millis(40)).await;

    let client = reqwest::Client::new();
    let resp = client
        .post(format!(
            "http://{addr}/admin/assistant/conversations/c1/turns"
        ))
        .header(header::COOKIE, format!("{SESSION_COOKIE_NAME}={sid}"))
        .json(&json!({"message": "hi"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn old_chat_route_is_absent() {
    let fx = boot(vec!["assistant.chat".into()]).await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("http://{}/admin/assistant/chat", fx.addr))
        .header(header::COOKIE, format!("{SESSION_COOKIE_NAME}={}", fx.sid))
        .json(&json!({"message": "hi"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
}
