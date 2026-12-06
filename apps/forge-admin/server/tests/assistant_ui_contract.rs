//! Task 27A: assistant UI contract — permission, pending_tool round-trip, empty allowlist, audit.

#![cfg(feature = "assistant")]

use forge_admin_server::http::{assistant_chat, AssistantGateway};
use forge_assistant::{
    load_profiles_from_toml, tool_call, AssistantRuntime, MemoryConversationStore, ModelStep,
    ScriptedModel, ToolCall, ToolDefinition, ToolResult, ToolSource, ToolSourceError,
};
use forge_auth::{
    shared_auth, AuthGateway, AuthService, AuthSessionMiddleware, MemorySessionStore,
    MemoryUserDirectory, UserAccount, UserStatus, SESSION_COOKIE_NAME,
};
use forge_kernel::core::{AttrMap, ModuleContext};
use forge_kernel::di::ContainerBuilder;
use forge_web::{HandlerFnBody, Method, Router};
use forge_web_axum::{serve_with_shutdown, ForgeAxumState};
use http::{header, StatusCode};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::net::TcpListener;

struct RefundSource {
    hits: AtomicUsize,
}

impl ToolSource for RefundSource {
    fn source_key(&self) -> &'static str {
        "capabilities"
    }

    fn tools(&self, _profile: &forge_assistant::AssistantProfile) -> Vec<ToolDefinition> {
        vec![ToolDefinition::new("payment.refund", "payment.refund")]
    }

    fn is_mutating(&self, tool_name: &str) -> bool {
        tool_name == "payment.refund"
    }

    fn invoke<'a>(
        &'a self,
        _ctx: ModuleContext,
        call: ToolCall,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<ToolResult, ToolSourceError>> + Send + 'a>,
    > {
        Box::pin(async move {
            self.hits.fetch_add(1, Ordering::SeqCst);
            Ok(ToolResult {
                value: json!({"refunded": call.arguments}),
            })
        })
    }
}

async fn free_addr() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    addr
}

struct Fixture {
    addr: SocketAddr,
    sid: String,
    source: Arc<RefundSource>,
    runtime: Arc<AssistantRuntime>,
    _handle: tokio::task::JoinHandle<()>,
}

async fn boot(permissions: Vec<String>, tools_line: &str) -> Fixture {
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

    let source = Arc::new(RefundSource {
        hits: AtomicUsize::new(0),
    });
    let model = Arc::new(ScriptedModel::new(vec![ModelStep::ToolCalls(vec![
        tool_call("payment.refund", json!({"order":"A"})),
    ])]));
    let store = Arc::new(MemoryConversationStore::new());
    let runtime = Arc::new(AssistantRuntime::new(model, vec![source.clone()], store));
    let profile = load_profiles_from_toml(&format!(
        r#"
name = "admin"
bundles = ["base"]
[assistant.operator]
instructions = "ops"
sources = ["capabilities"]
tools = {tools_line}
[assistant.operator.escalation]
max_turns = 20
handoff_queue = "ops"
"#
    ))
    .unwrap()
    .into_iter()
    .next()
    .unwrap();
    let gateway = AssistantGateway {
        runtime: runtime.clone(),
        profile,
    };

    let mut b = ContainerBuilder::new();
    b.bind::<dyn AuthGateway>(move || Ok(auth.clone())).unwrap();
    b.singleton::<AssistantGateway>(move || Ok(gateway.clone()))
        .unwrap();
    let container = b.build().unwrap();
    let router = Router::new()
        .layer(Arc::new(AuthSessionMiddleware::required()))
        .named(
            "host.assistant.chat",
            Method::POST,
            "/admin/assistant/chat",
            HandlerFnBody::new(assistant_chat),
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
    Fixture {
        addr,
        sid,
        source,
        runtime,
        _handle: handle,
    }
}

async fn post(fx: &Fixture, body: Value) -> (StatusCode, Value) {
    let resp = reqwest::Client::new()
        .post(format!("http://{}/admin/assistant/chat", fx.addr))
        .header(header::CONTENT_TYPE, "application/json")
        .header(
            header::COOKIE,
            format!("{}={}", SESSION_COOKIE_NAME, fx.sid),
        )
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = resp.status();
    let v = resp.json::<Value>().await.unwrap_or(json!({}));
    (status, v)
}

#[tokio::test]
async fn ui_contract_token_and_pending_tool_round_trip() {
    let fx = boot(
        vec!["assistant.chat".into(), "payment.refund".into()],
        r#"["payment.refund"]"#,
    )
    .await;
    let (status, body) = post(&fx, json!({"message": "refund A", "session_id": "ui-1"})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["kind"], "pending_confirmation");
    let token = body["token"].as_str().unwrap();
    assert!(!token.is_empty());
    assert_eq!(body["pending_tool"]["name"], "payment.refund");
    assert_eq!(body["pending_tool"]["arguments"]["order"], "A");

    let (status2, body2) = post(
        &fx,
        json!({
            "message": "",
            "session_id": "ui-1",
            "confirmation_token": token,
            "pending_tool": body["pending_tool"]
        }),
    )
    .await;
    assert_eq!(status2, StatusCode::OK, "{body2}");
    assert_eq!(body2["kind"], "message");
    assert_eq!(fx.source.hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn without_assistant_chat_permission_returns_403() {
    let fx = boot(vec!["payment.refund".into()], r#"["payment.refund"]"#).await;
    let (status, body) = post(&fx, json!({"message": "hi", "session_id": "no-perm"})).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
}

#[tokio::test]
async fn star_permission_grants_assistant_chat() {
    let fx = boot(vec!["*".into()], r#"["payment.refund"]"#).await;
    let (status, body) = post(&fx, json!({"message": "hi", "session_id": "star"})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn empty_tools_allowlist_denies_tools() {
    let fx = boot(vec!["assistant.chat".into()], "[]").await;
    let (status, body) = post(
        &fx,
        json!({"message": "refund", "session_id": "empty-tools"}),
    )
    .await;
    // Model proposes a tool, but allowlist is empty → forbidden.
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(fx.source.hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn audit_row_persisted_on_tool_confirm() {
    let fx = boot(
        vec!["assistant.chat".into(), "payment.refund".into()],
        r#"["payment.refund"]"#,
    )
    .await;
    let (status, body) = post(&fx, json!({"message": "refund", "session_id": "audit"})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let token = body["token"].as_str().unwrap();
    let (_s2, _) = post(
        &fx,
        json!({
            "message": "",
            "session_id": "audit",
            "confirmation_token": token,
            "pending_tool": body["pending_tool"]
        }),
    )
    .await;
    let rows = fx.runtime.audit_rows();
    assert!(
        rows.iter().any(|r| r.kind == "assistant.tool_call"
            && r.tool == "payment.refund"
            && r.decision == "pending_confirmation"),
        "{rows:?}"
    );
    assert!(
        rows.iter()
            .any(|r| r.decision == "confirmed" && r.tool == "payment.refund"),
        "{rows:?}"
    );
}

#[tokio::test]
async fn conversation_isolation_by_user_scoped_session() {
    // Same client session_id label must not collide across users — scoped_session_id
    // prefixes the authenticated user id (covered in unit test); here prove two
    // logical sessions under one user stay independent via distinct session_id.
    let fx = boot(
        vec!["assistant.chat".into(), "payment.refund".into()],
        r#"["payment.refund"]"#,
    )
    .await;
    let (s1, b1) = post(&fx, json!({"message": "refund", "session_id": "a"})).await;
    let (s2, b2) = post(&fx, json!({"message": "refund", "session_id": "b"})).await;
    assert_eq!(s1, StatusCode::OK);
    assert_eq!(s2, StatusCode::OK);
    assert_ne!(b1["token"], b2["token"]);
}
