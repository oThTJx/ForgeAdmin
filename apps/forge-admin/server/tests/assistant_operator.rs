//! Operator assistant HTTP surface (Plan 3B Task 9 / Task 27A) — feature `assistant`.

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

async fn boot(
    permissions: Vec<String>,
    tools: &[&str],
) -> (
    SocketAddr,
    String,
    Arc<RefundSource>,
    Arc<AssistantRuntime>,
    tokio::task::JoinHandle<()>,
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
        })
        .await
        .unwrap();
    let auth = shared_auth(svc);
    let session = auth.login("alice", "secret123").await.unwrap();

    let source = Arc::new(RefundSource {
        hits: AtomicUsize::new(0),
    });
    let model = Arc::new(ScriptedModel::new(vec![ModelStep::ToolCalls(vec![
        tool_call("payment.refund", json!({"order":"A"})),
    ])]));
    let store = Arc::new(MemoryConversationStore::new());
    let runtime = Arc::new(AssistantRuntime::new(model, vec![source.clone()], store));
    let tools_toml = tools
        .iter()
        .map(|t| format!("\"{t}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let profile = load_profiles_from_toml(&format!(
        r#"
name = "admin"
bundles = ["base"]
[assistant.operator]
instructions = "ops"
sources = ["capabilities"]
tools = [{tools_toml}]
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
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    (addr, session.session_id, source, runtime, handle)
}

async fn post_chat(addr: SocketAddr, cookie: Option<&str>, body: Value) -> (StatusCode, Value) {
    let client = reqwest::Client::new();
    let mut req = client
        .post(format!("http://{addr}/admin/assistant/chat"))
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
async fn unauthenticated_chat_is_401() {
    let (addr, _sid, _src, _rt, handle) = boot(
        vec!["assistant.chat".into(), "payment.refund".into()],
        &["payment.refund"],
    )
    .await;
    let (status, _) = post_chat(addr, None, json!({"message": "帮我退款订单 A"})).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    handle.abort();
}

#[tokio::test]
async fn refund_returns_pending_confirmation_without_side_effect() {
    let (addr, sid, source, runtime, handle) = boot(
        vec!["assistant.chat".into(), "payment.refund".into()],
        &["payment.refund"],
    )
    .await;
    let (status, body) = post_chat(
        addr,
        Some(&sid),
        json!({"message": "帮我退款订单 A", "session_id": "s1"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["kind"], "pending_confirmation");
    assert_eq!(body["pending_tool"]["name"], "payment.refund");
    assert_eq!(source.hits.load(Ordering::SeqCst), 0);

    let token = body["token"].as_str().expect("token");
    let pending_tool = body["pending_tool"].clone();
    let (status2, body2) = post_chat(
        addr,
        Some(&sid),
        json!({
            "message": "confirm",
            "session_id": "s1",
            "confirmation_token": token,
            "pending_tool": pending_tool
        }),
    )
    .await;
    assert_eq!(status2, StatusCode::OK, "{body2}");
    assert_eq!(body2["kind"], "message");
    assert_eq!(source.hits.load(Ordering::SeqCst), 1);
    let audit = runtime.audit_rows();
    assert!(audit.iter().any(|a| a.decision == "pending_confirmation"));
    assert!(audit.iter().any(|a| a.decision == "confirmed"));
    handle.abort();
}
