//! Operator assistant HTTP surface owned by `forge.module.assistant`.

use axum::Router;
use forge_assistant::{
    load_profiles_from_toml, tool_call, AssistantRuntime, MemoryConversationStore, ModelStep,
    ScriptedModel, ToolCall, ToolDefinition, ToolResult, ToolSource, ToolSourceError,
};
use forge_auth::{
    auth_session_required, shared_auth, AuthService, MemorySessionStore, MemoryUserDirectory,
    UserAccount, UserStatus, SESSION_COOKIE_NAME,
};
use forge_kernel::core::{AttrMap, ModuleContext};
use forge_module_assistant::{
    operator_routes, AssistantRuntimeSlot, AssistantRuntimeState, OperatorRuntimeState,
};
use forge_web_axum::serve_with_shutdown;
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

async fn ready_slot(
    tools_line: &str,
    source: Arc<RefundSource>,
) -> (AssistantRuntimeSlot, Arc<AssistantRuntime>) {
    let model = Arc::new(ScriptedModel::new(vec![ModelStep::ToolCalls(vec![
        tool_call("payment.refund", json!({"order":"A"})),
    ])]));
    let store = Arc::new(MemoryConversationStore::new());
    let runtime = Arc::new(AssistantRuntime::new(model, vec![source], store));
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
    let slot = AssistantRuntimeSlot::from_ready(AssistantRuntimeState {
        operator: OperatorRuntimeState {
            runtime: runtime.clone(),
            profile,
        },
        customer: None,
        kb: None,
    });
    (slot, runtime)
}

async fn boot(permissions: Vec<String>, tools_line: &str) -> Fixture {
    let source = Arc::new(RefundSource {
        hits: AtomicUsize::new(0),
    });
    let (slot, runtime) = ready_slot(tools_line, source.clone()).await;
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
        source,
        runtime,
        _handle: handle,
    }
}

async fn post(fx: &Fixture, cookie: Option<&str>, body: Value) -> (StatusCode, Value) {
    let client = reqwest::Client::new();
    let mut req = client
        .post(format!("http://{}/admin/assistant/chat", fx.addr))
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
    let fx = boot(
        vec!["assistant.chat".into(), "payment.refund".into()],
        r#"["payment.refund"]"#,
    )
    .await;
    let (status, _) = post(&fx, None, json!({"message": "帮我退款订单 A"})).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn without_assistant_chat_permission_returns_403() {
    let fx = boot(vec!["payment.refund".into()], r#"["payment.refund"]"#).await;
    let (status, body) = post(
        &fx,
        Some(&fx.sid),
        json!({"message": "hi", "session_id": "no-perm"}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
}

#[tokio::test]
async fn star_permission_grants_assistant_chat() {
    let fx = boot(vec!["*".into()], r#"["payment.refund"]"#).await;
    let (status, body) = post(
        &fx,
        Some(&fx.sid),
        json!({"message": "hi", "session_id": "star"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn refund_confirmation_executes_once_and_audits() {
    let fx = boot(
        vec!["assistant.chat".into(), "payment.refund".into()],
        r#"["payment.refund"]"#,
    )
    .await;
    let (status, body) = post(
        &fx,
        Some(&fx.sid),
        json!({"message": "帮我退款订单 A", "session_id": "s1"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["kind"], "pending_confirmation");
    assert_eq!(fx.source.hits.load(Ordering::SeqCst), 0);

    let token = body["token"].as_str().expect("token");
    let pending_tool = body["pending_tool"].clone();
    let (status2, body2) = post(
        &fx,
        Some(&fx.sid),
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
    assert_eq!(fx.source.hits.load(Ordering::SeqCst), 1);
    let audit = fx.runtime.audit_rows();
    assert!(audit.iter().any(|a| a.decision == "pending_confirmation"));
    assert!(audit.iter().any(|a| a.decision == "confirmed"));
}

#[tokio::test]
async fn uninitialized_slot_returns_503() {
    let operator_value = toml::Value::Table(toml::toml! {
        [operator]
        instructions = "ops"
    });
    let slot = AssistantRuntimeSlot::new(Some(operator_value)).unwrap();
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
        })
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

    let fx = Fixture {
        addr,
        sid,
        source: Arc::new(RefundSource {
            hits: AtomicUsize::new(0),
        }),
        runtime: Arc::new(AssistantRuntime::new(
            Arc::new(ScriptedModel::new(vec![])),
            vec![],
            Arc::new(MemoryConversationStore::new()),
        )),
        _handle: handle,
    };
    let (status, body) = post(
        &fx,
        Some(&fx.sid),
        json!({"message": "hi", "session_id": "cold"}),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
}
