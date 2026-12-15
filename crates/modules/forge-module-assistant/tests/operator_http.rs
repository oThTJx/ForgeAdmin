//! Task 10: operator turn HTTP surface.

use axum::Router;
use forge_agent::{
    AgentApprovalPolicy, AgentMessage, IdempotencySupport, MemoryModelAttemptStore, ModelFuture,
    ModelGateway, ModelRequest, ModelResponse, ModelTurnEvent, ModelTurnStream, PendingToolCall,
    StreamingModelGateway, TokenUsage, ToolCallKey, ToolContext, ToolDefinition, ToolFuture,
    ToolHandler, ToolOrigin, ToolRegistry, ToolSchema,
};
use forge_assistant::{
    load_profiles_from_toml, AssistantAgentStore, AssistantTurnService, Audience,
    MemoryAssistantAgentStore, MemoryAuditSink,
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
    boot_with_store(Arc::new(MemoryAssistantAgentStore::new()), permissions).await
}

async fn boot_with_store(
    store: Arc<MemoryAssistantAgentStore>,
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
        store as Arc<dyn AssistantAgentStore>,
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

    let slot = AssistantRuntimeSlot::from_ready(
        AssistantRuntimeState {
            operator: OperatorRuntimeState {
                turns,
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
            locale: "en-US".into(),
        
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
async fn conversation_routes_list_rename_delete_and_run_summary() {
    let store = Arc::new(MemoryAssistantAgentStore::new());
    let (addr, sid, _hits, _h) = boot_with_store(
        Arc::clone(&store),
        vec!["assistant.chat".into(), "docs.search".into()],
    )
    .await;
    let client = reqwest::Client::new();
    let cookie = format!("{SESSION_COOKIE_NAME}={sid}");

    let unauth = client
        .get(format!("http://{addr}/admin/assistant/conversations"))
        .send()
        .await
        .unwrap();
    assert!(
        unauth.status() == StatusCode::UNAUTHORIZED || unauth.status() == StatusCode::FORBIDDEN,
        "{}",
        unauth.status()
    );

    let (addr_forbidden, sid_forbidden, _h2, _j2) =
        boot_with_permissions(vec!["docs.search".into()]).await;
    let forbidden = client
        .get(format!(
            "http://{addr_forbidden}/admin/assistant/conversations"
        ))
        .header(
            header::COOKIE,
            format!("{SESSION_COOKIE_NAME}={sid_forbidden}"),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);

    let scope = forge_contracts::capability::TenantScope::default_tenant().scope_key();
    for (cid, at) in [("c-a", 100u64), ("c-b", 200)] {
        store
            .upsert_thread(forge_assistant::AssistantThread {
                conversation_id: cid.into(),
                actor_user_id: "u1".into(),
                tenant: forge_contracts::capability::TenantScope::default_tenant(),
                scope_key: scope.clone(),
                audience: Audience::Operator,
                summary: format!("sum-{cid}"),
                active_run_id: None,
                version: 1,
                deleted_at_unix: None,
                updated_at_unix: at,
            })
            .await
            .unwrap();
        store.set_thread_updated_at(&scope, "u1", Audience::Operator, cid, at);
    }

    let list = client
        .get(format!(
            "http://{addr}/admin/assistant/conversations?pagination[pageSize]=10"
        ))
        .header(header::COOKIE, &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(list.status(), StatusCode::OK);
    let list_body: Value = list.json().await.unwrap();
    let items = list_body["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["conversation_id"], "c-b");

    let bad_rename = client
        .patch(format!("http://{addr}/admin/assistant/conversations/c-b"))
        .header(header::COOKIE, &cookie)
        .json(&json!({"summary": ""}))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_rename.status(), StatusCode::BAD_REQUEST);

    let rename = client
        .patch(format!("http://{addr}/admin/assistant/conversations/c-b"))
        .header(header::COOKIE, &cookie)
        .json(&json!({"summary": "renamed"}))
        .send()
        .await
        .unwrap();
    assert_eq!(rename.status(), StatusCode::OK);

    let del = client
        .delete(format!("http://{addr}/admin/assistant/conversations/c-a"))
        .header(header::COOKIE, &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(del.status(), StatusCode::OK);
    let del2 = client
        .delete(format!("http://{addr}/admin/assistant/conversations/c-a"))
        .header(header::COOKIE, &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(del2.status(), StatusCode::OK);

    let tombstoned = client
        .get(format!("http://{addr}/admin/assistant/conversations/c-a"))
        .header(header::COOKIE, &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(tombstoned.status(), StatusCode::NOT_FOUND);

    let mut state = forge_agent::AgentRunState::new("run-sum", "c-b", "hi", vec![]);
    state
        .metadata
        .insert("last_invocation_id".into(), json!("inv-missing"));
    store
        .save_run_state(
            &scope,
            "u1",
            &forge_contracts::capability::TenantScope::default_tenant(),
            &state,
            None,
        )
        .await
        .unwrap();

    let summary = client
        .get(format!("http://{addr}/admin/assistant/runs/run-sum"))
        .header(header::COOKIE, &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(summary.status(), StatusCode::OK);
    let sum_body: Value = summary.json().await.unwrap();
    assert_eq!(sum_body["run_id"], "run-sum");
    assert!(sum_body["cost_micros"].is_null());

    let foreign = client
        .get(format!("http://{addr}/admin/assistant/runs/no-such"))
        .header(header::COOKIE, &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(foreign.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn regenerate_reuses_last_user_without_duplicate_and_conflicts_when_active() {
    let store = Arc::new(MemoryAssistantAgentStore::new());
    let (addr, sid, hits, _h) = boot_with_store(
        Arc::clone(&store),
        vec!["assistant.chat".into(), "docs.search".into()],
    )
    .await;
    let client = reqwest::Client::new();
    let cookie = format!("{SESSION_COOKIE_NAME}={sid}");

    let start = client
        .post(format!(
            "http://{addr}/admin/assistant/conversations/c-regen/turns"
        ))
        .header(header::COOKIE, &cookie)
        .json(&json!({"message": "regen me"}))
        .send()
        .await
        .unwrap();
    assert_eq!(start.status(), StatusCode::OK);
    let started: Value = start.json().await.unwrap();
    let first_run = started["run_id"].as_str().unwrap().to_string();

    let mut hist_body = json!({});
    for _ in 0..50 {
        let hist = client
            .get(format!(
                "http://{addr}/admin/assistant/conversations/c-regen"
            ))
            .header(header::COOKIE, &cookie)
            .send()
            .await
            .unwrap();
        hist_body = hist.json().await.unwrap();
        let done = hist_body["active_run_id"].is_null() || hist_body["active_run_status"] == "done";
        if done && hits.load(Ordering::SeqCst) >= 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let msgs = hist_body["messages"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let user_before = msgs.iter().filter(|m| m["role"] == "user").count();
    assert!(user_before >= 1);

    let regen = client
        .post(format!(
            "http://{addr}/admin/assistant/conversations/c-regen/regenerate"
        ))
        .header(header::COOKIE, &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(regen.status(), StatusCode::OK);
    let regen_body: Value = regen.json().await.unwrap();
    let second_run = regen_body["run_id"].as_str().unwrap().to_string();
    assert_ne!(first_run, second_run);

    // Seed a conversation with an active run to prove regenerate returns 409.
    let scope = forge_contracts::capability::TenantScope::default_tenant().scope_key();
    let mut active = store
        .upsert_thread(forge_assistant::AssistantThread {
            conversation_id: "c-active".into(),
            actor_user_id: "u1".into(),
            tenant: forge_contracts::capability::TenantScope::default_tenant(),
            scope_key: scope.clone(),
            audience: Audience::Operator,
            summary: String::new(),
            active_run_id: None,
            version: 1,
            deleted_at_unix: None,
            updated_at_unix: 1,
        })
        .await
        .unwrap();
    store
        .append_message(
            forge_assistant::AssistantMessage {
                conversation_id: "c-active".into(),
                scope_key: scope.clone(),
                actor_user_id: "u1".into(),
                message_seq: 1,
                role: forge_agent::AgentRole::User,
                payload: serde_json::to_value(forge_agent::AgentMessage::user("held")).unwrap(),
                run_id: None,
                at_unix: 1,
            },
            1,
        )
        .await
        .unwrap();
    store
        .claim_active_run(&mut active, "run-held", 1)
        .await
        .unwrap();

    let conflict = client
        .post(format!(
            "http://{addr}/admin/assistant/conversations/c-active/regenerate"
        ))
        .header(header::COOKIE, &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(conflict.status(), StatusCode::CONFLICT);

    for _ in 0..50 {
        let hist = client
            .get(format!(
                "http://{addr}/admin/assistant/conversations/c-regen"
            ))
            .header(header::COOKIE, &cookie)
            .send()
            .await
            .unwrap();
        hist_body = hist.json().await.unwrap();
        if hist_body["active_run_id"].is_null() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let msgs_after = hist_body["messages"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let user_after = msgs_after.iter().filter(|m| m["role"] == "user").count();
    assert_eq!(user_after, user_before);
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

#[tokio::test]
async fn feedback_upserts_per_run_actor_and_exports_without_secrets() {
    let store = Arc::new(MemoryAssistantAgentStore::new());
    let (addr, sid, hits, _h) = boot_with_store(
        Arc::clone(&store),
        vec!["assistant.chat".into(), "docs.search".into()],
    )
    .await;
    let client = reqwest::Client::new();
    let cookie = format!("{SESSION_COOKIE_NAME}={sid}");

    let start = client
        .post(format!(
            "http://{addr}/admin/assistant/conversations/c-fb/turns"
        ))
        .header(header::COOKIE, &cookie)
        .json(&json!({"message": "rate me"}))
        .send()
        .await
        .unwrap();
    assert_eq!(start.status(), StatusCode::OK);
    let started: Value = start.json().await.unwrap();
    let run_id = started["run_id"].as_str().unwrap().to_string();

    for _ in 0..50 {
        if hits.load(Ordering::SeqCst) >= 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    let first = client
        .post(format!(
            "http://{addr}/admin/assistant/runs/{run_id}/feedback"
        ))
        .header(header::COOKIE, &cookie)
        .json(&json!({"rating": 1, "comment": "good"}))
        .send()
        .await
        .unwrap();
    assert_eq!(
        first.status(),
        StatusCode::OK,
        "{}",
        first.text().await.unwrap()
    );
    let body: Value = first.json().await.unwrap();
    assert_eq!(body["rating"], 1);
    assert_eq!(body["comment"], "good");

    let second = client
        .post(format!(
            "http://{addr}/admin/assistant/runs/{run_id}/feedback"
        ))
        .header(header::COOKIE, &cookie)
        .json(&json!({"rating": -1, "comment": "changed"}))
        .send()
        .await
        .unwrap();
    assert_eq!(second.status(), StatusCode::OK);
    let body2: Value = second.json().await.unwrap();
    assert_eq!(body2["rating"], -1);

    let got = client
        .get(format!(
            "http://{addr}/admin/assistant/runs/{run_id}/feedback"
        ))
        .header(header::COOKIE, &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(got.status(), StatusCode::OK);
    let mine: Value = got.json().await.unwrap();
    assert_eq!(mine["rating"], -1);

    let export = store
        .list_feedback_eval_rows("tenant:default", 10)
        .await
        .unwrap();
    assert_eq!(export.len(), 1);
    assert_eq!(export[0].rating, -1);
    let encoded = serde_json::to_value(&export[0]).unwrap();
    assert!(encoded.get("prompt").is_none());
    assert!(encoded.get("system").is_none());
    assert!(encoded.get("secret").is_none());
    assert!(encoded.get("api_key").is_none());
    assert!(encoded.get("input_summary").is_some());
    assert!(encoded.get("output_summary").is_some());

    let bad = client
        .post(format!(
            "http://{addr}/admin/assistant/runs/{run_id}/feedback"
        ))
        .header(header::COOKIE, &cookie)
        .json(&json!({"rating": 0}))
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);

    let missing = client
        .post(format!(
            "http://{addr}/admin/assistant/runs/no-such/feedback"
        ))
        .header(header::COOKIE, &cookie)
        .json(&json!({"rating": 1}))
        .send()
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
}
