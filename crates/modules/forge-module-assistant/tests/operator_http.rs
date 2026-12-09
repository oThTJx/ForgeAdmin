//! Task 10: operator turn HTTP surface.

use axum::Router;
use forge_agent::{
    AgentApprovalPolicy, AgentMessage, IdempotencySupport, MemoryModelAttemptStore, ModelFuture,
    ModelGateway, ModelRequest, ModelResponse, ModelTurnEvent, ModelTurnStream, PendingToolCall,
    StreamingModelGateway, TokenUsage, ToolCallKey, ToolContext, ToolDefinition, ToolFuture,
    ToolHandler, ToolOrigin, ToolRegistry, ToolSchema,
};
use forge_assistant::{
    load_profiles_from_toml, AssistantTurnService, MemoryAssistantAgentStore, MemoryAuditSink,
};
use forge_auth::{
    auth_session_required, shared_auth, AuthService, MemorySessionStore, MemoryUserDirectory,
    UserAccount, UserStatus, SESSION_COOKIE_NAME,
};
use forge_kernel::core::AttrMap;
use forge_module_assistant::{
    operator_routes, AssistantRuntimeSlot, AssistantRuntimeState, OperatorRuntimeState,
};
use forge_web_axum::serve_with_shutdown;
use futures_util::stream;
use http::{header, StatusCode};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::net::TcpListener;

struct ScriptedModel {
    rounds: std::sync::Mutex<Vec<ModelResponse>>,
}

impl ModelGateway for ScriptedModel {
    fn complete<'a>(&'a self, _request: &'a ModelRequest) -> ModelFuture<'a> {
        Box::pin(async move {
            let mut guard = self.rounds.lock().expect("poison");
            if guard.is_empty() {
                return Ok(ModelResponse {
                    message: AgentMessage::assistant("done"),
                    tool_calls: vec![],
                    usage: TokenUsage {
                        input_tokens: 1,
                        output_tokens: 1,
                    },
                    raw: None,
                });
            }
            Ok(guard.remove(0))
        })
    }
}

impl StreamingModelGateway for ScriptedModel {
    fn stream_complete<'a>(&'a self, request: &'a ModelRequest) -> ModelTurnStream<'a> {
        Box::pin(stream::once(async move {
            let response = ModelGateway::complete(self, request).await?;
            Ok(ModelTurnEvent::Completed(response))
        }))
    }
}

struct CountingHandler {
    hits: Arc<AtomicUsize>,
}

impl ToolHandler for CountingHandler {
    fn invoke<'a>(&'a self, ctx: ToolContext<'a>) -> ToolFuture<'a> {
        let hits = Arc::clone(&self.hits);
        Box::pin(async move {
            hits.fetch_add(1, Ordering::SeqCst);
            Ok(json!({ "echo": ctx.input }))
        })
    }
}

async fn free_addr() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    addr
}

async fn boot() -> (
    SocketAddr,
    String,
    Arc<AtomicUsize>,
    tokio::task::JoinHandle<()>,
) {
    boot_with_permissions(vec!["assistant.chat".into(), "docs.search".into()]).await
}

async fn boot_with_permissions(
    permissions: Vec<String>,
) -> (
    SocketAddr,
    String,
    Arc<AtomicUsize>,
    tokio::task::JoinHandle<()>,
) {
    let hits = Arc::new(AtomicUsize::new(0));
    let schema = ToolSchema::from_parts(
        "docs.search",
        "search",
        json!({"type":"object","properties":{},"additionalProperties":false}),
        None,
        ToolOrigin::BuiltIn {
            name: "docs.search".into(),
        },
        AgentApprovalPolicy::None,
        "docs.search",
        "ReadOnly",
        "LocalKey",
    );
    let def =
        ToolDefinition::from_schema(schema.clone(), "docs.search", IdempotencySupport::LocalKey);
    let mut tools = ToolRegistry::new();
    tools.register(
        def,
        Arc::new(CountingHandler {
            hits: Arc::clone(&hits),
        }),
    );
    let call = PendingToolCall {
        tool_call_key: ToolCallKey::new(1, "c1"),
        provider_call_id: "c1".into(),
        name: schema.name.clone(),
        arguments: json!({}),
        schema_hash: schema.fingerprint.schema_hash.clone(),
        approval: schema.approval,
        origin: schema.fingerprint.origin.clone(),
    };
    let model = Arc::new(ScriptedModel {
        rounds: std::sync::Mutex::new(vec![
            ModelResponse {
                message: AgentMessage::assistant_with_calls("searching", vec![call.clone()]),
                tool_calls: vec![call],
                usage: TokenUsage {
                    input_tokens: 1,
                    output_tokens: 1,
                },
                raw: None,
            },
            ModelResponse {
                message: AgentMessage::assistant("found it"),
                tool_calls: vec![],
                usage: TokenUsage {
                    input_tokens: 1,
                    output_tokens: 1,
                },
                raw: None,
            },
        ]),
    });
    let turns = Arc::new(AssistantTurnService::new(
        model,
        tools,
        Arc::new(MemoryAssistantAgentStore::new()),
        Arc::new(MemoryAuditSink::new()),
        Arc::new(MemoryModelAttemptStore::new()),
    ));
    let profile = load_profiles_from_toml(
        r#"
name = "admin"
bundles = ["base"]
[assistant.operator]
instructions = "ops"
sources = ["capabilities"]
tools = ["docs.search"]
[assistant.operator.escalation]
max_turns = 20
handoff_queue = "ops"
"#,
    )
    .unwrap()
    .into_iter()
    .next()
    .unwrap();

    let slot = AssistantRuntimeSlot::from_ready(AssistantRuntimeState {
        operator: OperatorRuntimeState { turns, profile },
        customer: None,
        kb: None,
    });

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
    (addr, sid, hits, handle)
}

#[tokio::test]
async fn unauthenticated_is_rejected() {
    let (addr, _sid, _hits, _h) = boot().await;
    let res = reqwest::Client::new()
        .post(format!(
            "http://{addr}/admin/assistant/conversations/c1/turns"
        ))
        .json(&json!({"message":"hi"}))
        .send()
        .await
        .unwrap();
    assert!(
        res.status() == StatusCode::UNAUTHORIZED || res.status() == StatusCode::FORBIDDEN,
        "{}",
        res.status()
    );
}

#[tokio::test]
async fn start_turn_returns_run_and_old_chat_absent() {
    let (addr, sid, hits, _h) = boot().await;
    let client = reqwest::Client::new();
    let cookie = format!("{SESSION_COOKIE_NAME}={sid}");
    let missing = client
        .post(format!("http://{addr}/admin/assistant/chat"))
        .header(header::COOKIE, &cookie)
        .json(&json!({"message":"hi"}))
        .send()
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);

    let start = client
        .post(format!(
            "http://{addr}/admin/assistant/conversations/c1/turns"
        ))
        .header(header::COOKIE, &cookie)
        .json(&json!({"message":"hello"}))
        .send()
        .await
        .unwrap();
    assert_eq!(start.status(), StatusCode::OK);
    let body: Value = start.json().await.unwrap();
    assert_eq!(body["conversation_id"], "c1");
    assert!(body["run_id"].as_str().unwrap().len() > 8);
    // Accept returns immediately; drive continues asynchronously.
    assert_eq!(body["status"], "awaiting_model");

    let mut hist_body = json!({});
    for _ in 0..50 {
        let hist = client
            .get(format!("http://{addr}/admin/assistant/conversations/c1"))
            .header(header::COOKIE, &cookie)
            .send()
            .await
            .unwrap();
        assert_eq!(hist.status(), StatusCode::OK);
        hist_body = hist.json().await.unwrap();
        let done = hist_body["active_run_id"].is_null() || hist_body["active_run_status"] == "done";
        if done && hits.load(Ordering::SeqCst) >= 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(
        hits.load(Ordering::SeqCst) >= 1,
        "async drive should invoke tools"
    );
    assert!(!hist_body["messages"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn reconcile_and_abandon_require_review_permission() {
    let (addr, sid, _hits, _h) = boot_with_permissions(vec!["assistant.chat".into()]).await;
    let client = reqwest::Client::new();
    let cookie = format!("{SESSION_COOKIE_NAME}={sid}");
    for (path, body) in [
        (
            "reconcile",
            json!({"tool_call_key": "turn:1:call:c1", "result": {"ok": true}}),
        ),
        ("abandon", json!({})),
    ] {
        let res = client
            .post(format!("http://{addr}/admin/assistant/runs/r1/{path}"))
            .header(header::COOKIE, &cookie)
            .json(&body)
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "{path}");
    }
}
