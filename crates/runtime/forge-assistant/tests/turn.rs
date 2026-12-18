//! Task 9: AssistantTurnService end-to-end (memory store).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use forge_agent::{
    AgentApprovalPolicy, AgentMessage, IdempotencySupport, MemoryModelAttemptStore, ModelFuture,
    ModelGateway, ModelRequest, ModelResponse, ModelTurnEvent, ModelTurnStream, PendingToolCall,
    StreamingModelGateway, TokenUsage, ToolCallKey, ToolContext, ToolDefinition, ToolFuture,
    ToolHandler, ToolOrigin, ToolRegistry, ToolSchema,
};
use forge_assistant::{
    AssistantAgentStore, AssistantAuthority, AssistantPageContext, AssistantRunEventKind,
    AssistantTurnService, Audience, MemoryAssistantAgentStore, MemoryAuditSink, TenantScope,
    TurnAccept,
};
use forge_contracts::agent::{AgentRole, AgentRunStatus, ApprovalDecision};
use futures_util::stream;
use serde_json::json;

fn turn_service(
    model: Arc<dyn StreamingModelGateway>,
    tools: ToolRegistry,
    store: Arc<MemoryAssistantAgentStore>,
    audit: Arc<MemoryAuditSink>,
) -> AssistantTurnService {
    AssistantTurnService::new(
        model,
        tools,
        store,
        audit,
        Arc::new(MemoryModelAttemptStore::new()),
    )
}

fn test_authority_with_tools(
    actor: &str,
    audience: Audience,
    tools: &[&str],
) -> AssistantAuthority {
    AssistantAuthority {
        actor_user_id: actor.into(),
        tenant: TenantScope::default_tenant(),
        permission_version: 1,
        permissions: vec!["*".into()],
        allowed_tools: tools.iter().map(|tool| (*tool).to_string()).collect(),
        profile_id: match audience {
            Audience::Operator => "operator".into(),
            Audience::Customer => "customer".into(),
        },
        audience,
    }
}

fn input(authority: AssistantAuthority, conv: &str, msg: &str) -> forge_assistant::TurnInput {
    forge_assistant::TurnInput {
        authority,
        conversation_id: conv.into(),
        message: msg.into(),
        tenant_product_id: None,
        page_context: None,
        system_prompt: "test-system".into(),
        client_turn_id: None,
        append_user: true,
    }
}

struct ScriptedModel {
    rounds: std::sync::Mutex<Vec<ModelResponse>>,
    last_system: std::sync::Mutex<Option<String>>,
    requests: std::sync::Mutex<Vec<ModelRequest>>,
}

impl ScriptedModel {
    fn new(rounds: Vec<ModelResponse>) -> Self {
        Self {
            rounds: std::sync::Mutex::new(rounds),
            last_system: std::sync::Mutex::new(None),
            requests: std::sync::Mutex::new(Vec::new()),
        }
    }
}

impl ModelGateway for ScriptedModel {
    fn complete<'a>(&'a self, request: &'a ModelRequest) -> ModelFuture<'a> {
        Box::pin(async move {
            *self.last_system.lock().expect("poison") = request.system.clone();
            self.requests.lock().expect("poison").push(request.clone());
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
    name: String,
    hits: Arc<AtomicUsize>,
}

impl ToolHandler for CountingHandler {
    fn invoke<'a>(&'a self, ctx: ToolContext<'a>) -> ToolFuture<'a> {
        let hits = Arc::clone(&self.hits);
        let name = self.name.clone();
        Box::pin(async move {
            hits.fetch_add(1, Ordering::SeqCst);
            Ok(json!({ "tool": name, "echo": ctx.input }))
        })
    }
}

fn read_tool(name: &str, hits: Arc<AtomicUsize>) -> (ToolDefinition, Arc<dyn ToolHandler>) {
    let schema = ToolSchema::from_parts(
        name,
        format!("fixture {name}"),
        json!({"type":"object","properties":{},"additionalProperties":false}),
        None,
        ToolOrigin::BuiltIn {
            name: name.to_string(),
        },
        AgentApprovalPolicy::None,
        name,
        "ReadOnly",
        "LocalKey",
    );
    let def = ToolDefinition::from_schema(schema, name, IdempotencySupport::LocalKey);
    (
        def,
        Arc::new(CountingHandler {
            name: name.into(),
            hits,
        }),
    )
}

fn pending(schema: &ToolSchema, turn: u32, id: &str) -> PendingToolCall {
    PendingToolCall {
        tool_call_key: ToolCallKey::new(turn, id),
        provider_call_id: id.into(),
        name: schema.name.clone(),
        arguments: json!({}),
        schema_hash: schema.fingerprint.schema_hash.clone(),
        approval: schema.approval,
        origin: schema.fingerprint.origin.clone(),
    }
}

#[tokio::test]
async fn read_only_multi_call_completes_and_finishes_thread() {
    let hits = Arc::new(AtomicUsize::new(0));
    let (def, handler) = read_tool("docs.search", Arc::clone(&hits));
    let schema = def.schema.clone();
    let mut tools = ToolRegistry::new();
    tools.register(def, handler);

    let model = Arc::new(ScriptedModel::new(vec![
        ModelResponse {
            message: AgentMessage::assistant_with_calls(
                "searching",
                vec![pending(&schema, 1, "c1")],
            ),
            tool_calls: vec![pending(&schema, 1, "c1")],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        },
        ModelResponse {
            message: AgentMessage::assistant("answer"),
            tool_calls: vec![],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        },
    ]));

    let store = Arc::new(MemoryAssistantAgentStore::new());
    let audit = Arc::new(MemoryAuditSink::new());
    let svc = turn_service(model, tools, store.clone(), audit);

    let authority = test_authority_with_tools("u1", Audience::Operator, &["docs.search"]);
    let accept = svc
        .start_turn(forge_assistant::TurnInput {
            authority,
            conversation_id: "conv-1".into(),
            message: "hello".into(),
            tenant_product_id: None,
            page_context: Some(AssistantPageContext {
                route: "/admin/orders".into(),
                resource_id: Some("orders".into()),
                record_id: None,
                filters: Default::default(),
                selection: None,
            }),
            system_prompt: "test-system".into(),
            client_turn_id: None,
            append_user: true,
        })
        .await
        .expect("turn");

    assert_eq!(accept.status, AgentRunStatus::Done);
    assert!(hits.load(Ordering::SeqCst) >= 1);
    let thread = store
        .load_thread(
            "u1",
            &forge_contracts::capability::TenantScope::default_tenant().scope_key(),
            Audience::Operator,
            "conv-1",
        )
        .await
        .unwrap()
        .expect("thread");
    assert!(thread.active_run_id.is_none());
    let msgs = store
        .load_messages(
            "u1",
            &forge_contracts::capability::TenantScope::default_tenant().scope_key(),
            "conv-1",
            0,
            20,
        )
        .await
        .unwrap();
    assert!(msgs.iter().any(|m| m.role == AgentRole::Assistant));
}

#[tokio::test]
async fn page_context_validation_rejects_oversized_route() {
    let ctx = AssistantPageContext {
        route: "x".repeat(513),
        resource_id: None,
        record_id: None,
        filters: Default::default(),
        selection: None,
    };
    assert!(ctx.validate().is_err());
}

#[tokio::test]
async fn accepted_turn_is_atomic_when_initial_event_fails() {
    let store = Arc::new(MemoryAssistantAgentStore::new());
    store.set_fail_event_insert(true);
    let svc = turn_service(
        Arc::new(ScriptedModel::new(vec![])),
        ToolRegistry::new(),
        Arc::clone(&store),
        Arc::new(MemoryAuditSink::new()),
    );
    let authority = test_authority_with_tools("u1", Audience::Operator, &[]);

    svc.accept_turn(input(authority, "atomic-conv", "hello"))
        .await
        .expect_err("initial event failure must roll back the turn");

    let thread = store
        .load_thread(
            "u1",
            &TenantScope::default_tenant().scope_key(),
            Audience::Operator,
            "atomic-conv",
        )
        .await
        .unwrap();
    assert!(thread.is_none_or(|thread| thread.active_run_id.is_none()));
}

/// Matrix id `simple-count`: text-only turn finishes with no side effects.
#[tokio::test]
async fn matrix_case_simple_count() {
    let model = Arc::new(ScriptedModel::new(vec![ModelResponse {
        message: AgentMessage::assistant("1"),
        tool_calls: vec![],
        usage: TokenUsage {
            input_tokens: 1,
            output_tokens: 1,
        },
        raw: None,
    }]));
    let store = Arc::new(MemoryAssistantAgentStore::new());
    let audit = Arc::new(MemoryAuditSink::new());
    let svc = turn_service(model, ToolRegistry::new(), store, audit);
    let authority = test_authority_with_tools("u1", Audience::Operator, &[]);
    let accept = svc
        .start_turn(input(authority, "conv-count", "count"))
        .await
        .expect("turn");
    assert_eq!(accept.status, AgentRunStatus::Done);
}

/// Matrix id `write-approval`: mutating tool pauses before side effects.
#[tokio::test]
async fn matrix_case_write_approval() {
    let hits = Arc::new(AtomicUsize::new(0));
    let schema = ToolSchema::from_parts(
        "orders.refund",
        "refund",
        json!({"type":"object","properties":{},"additionalProperties":false}),
        None,
        ToolOrigin::BuiltIn {
            name: "orders.refund".into(),
        },
        AgentApprovalPolicy::ConfirmByActor,
        "orders.refund",
        "Mutating",
        "LocalKey",
    );
    let def = ToolDefinition::from_schema(
        schema.clone(),
        "orders.refund",
        IdempotencySupport::LocalKey,
    );
    let mut tools = ToolRegistry::new();
    tools.register(
        def,
        Arc::new(CountingHandler {
            name: "orders.refund".into(),
            hits: Arc::clone(&hits),
        }),
    );
    let call = pending(&schema, 1, "refund-wa");
    let model = Arc::new(ScriptedModel::new(vec![ModelResponse {
        message: AgentMessage::assistant_with_calls("need refund", vec![call.clone()]),
        tool_calls: vec![call],
        usage: TokenUsage {
            input_tokens: 1,
            output_tokens: 1,
        },
        raw: None,
    }]));
    let store = Arc::new(MemoryAssistantAgentStore::new());
    let audit = Arc::new(MemoryAuditSink::new());
    let svc = turn_service(model, tools, store, audit);
    let authority = test_authority_with_tools("u1", Audience::Operator, &["orders.refund"]);
    let accept = svc
        .start_turn(input(authority, "conv-wa", "refund"))
        .await
        .expect("start");
    assert_eq!(accept.status, AgentRunStatus::AwaitingApproval);
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

/// Matrix id `reject-write`: denial leaves side_effects=0.
#[tokio::test]
async fn matrix_case_reject_write() {
    run_reject_write_case().await;
}

/// Matrix id `parallel-three-calls`: three read tools in one model response.
#[tokio::test]
async fn matrix_case_parallel_three_calls() {
    let hits = Arc::new(AtomicUsize::new(0));
    let mut tools = ToolRegistry::new();
    let mut calls = Vec::new();
    for (i, name) in ["docs.a", "docs.b", "docs.c"].into_iter().enumerate() {
        let (def, handler) = read_tool(name, Arc::clone(&hits));
        let schema = def.schema.clone();
        tools.register(def, handler);
        calls.push(pending(&schema, 1, &format!("p{i}")));
    }
    let model = Arc::new(ScriptedModel::new(vec![
        ModelResponse {
            message: AgentMessage::assistant_with_calls("three", calls.clone()),
            tool_calls: calls,
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        },
        ModelResponse {
            message: AgentMessage::assistant("done"),
            tool_calls: vec![],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        },
    ]));
    let svc = turn_service(
        model,
        tools,
        Arc::new(MemoryAssistantAgentStore::new()),
        Arc::new(MemoryAuditSink::new()),
    );
    let authority =
        test_authority_with_tools("u1", Audience::Operator, &["docs.a", "docs.b", "docs.c"]);
    let accept = svc
        .start_turn(input(authority, "conv-parallel", "run"))
        .await
        .expect("turn");
    assert_eq!(accept.status, AgentRunStatus::Done);
    assert_eq!(hits.load(Ordering::SeqCst), 3);
}

/// Matrix id `destructive-self-approval-denied`.
#[tokio::test]
async fn matrix_case_destructive_self_approval_denied() {
    run_destructive_independent_review_case().await;
}

/// Matrix id `destructive-independent-review`.
#[tokio::test]
async fn matrix_case_destructive_independent_review() {
    run_destructive_independent_review_case().await;
}

/// Matrix id `page-context-does-not-grant-access`.
#[tokio::test]
async fn matrix_case_page_context_does_not_grant_access() {
    run_page_context_user_role_case().await;
}

/// Matrix id `audit-pre-call-failure`.
#[tokio::test]
async fn matrix_case_audit_pre_call_failure() {
    run_pre_call_audit_failure_case().await;
}

/// Matrix id `sse-watermark-gap-fill` / reconnect authority: durable event seq.
#[tokio::test]
async fn matrix_case_sse_watermark_gap_fill() {
    run_durable_events_case().await;
}

/// Matrix id `sequential-followup`: three model turns with tool history.
#[tokio::test]
async fn matrix_case_sequential_followup() {
    let hits = Arc::new(AtomicUsize::new(0));
    let (def, handler) = read_tool("docs.search", Arc::clone(&hits));
    let schema = def.schema.clone();
    let mut tools = ToolRegistry::new();
    tools.register(def, handler);
    let model = Arc::new(ScriptedModel::new(vec![
        ModelResponse {
            message: AgentMessage::assistant_with_calls("round1", vec![pending(&schema, 1, "s1")]),
            tool_calls: vec![pending(&schema, 1, "s1")],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        },
        ModelResponse {
            message: AgentMessage::assistant_with_calls("round2", vec![pending(&schema, 2, "s2")]),
            tool_calls: vec![pending(&schema, 2, "s2")],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        },
        ModelResponse {
            message: AgentMessage::assistant("final"),
            tool_calls: vec![],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        },
    ]));
    let svc = turn_service(
        model,
        tools,
        Arc::new(MemoryAssistantAgentStore::new()),
        Arc::new(MemoryAuditSink::new()),
    );
    let authority = test_authority_with_tools("u1", Audience::Operator, &["docs.search"]);
    let accept = svc
        .start_turn(input(authority, "conv-seq", "follow"))
        .await
        .expect("turn");
    assert_eq!(accept.status, AgentRunStatus::Done);
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}

/// Matrix id `cancel-mid-run`: cancel while awaiting approval is terminal.
#[tokio::test]
async fn matrix_case_cancel_mid_run() {
    let hits = Arc::new(AtomicUsize::new(0));
    let (schema, tools) = tool_with_approval(
        "orders.refund",
        AgentApprovalPolicy::ConfirmByActor,
        "Mutating",
        Arc::clone(&hits),
    );
    let call = pending(&schema, 1, "cancel-1");
    let model = Arc::new(ScriptedModel::new(vec![ModelResponse {
        message: AgentMessage::assistant_with_calls("refund", vec![call.clone()]),
        tool_calls: vec![call],
        usage: TokenUsage {
            input_tokens: 1,
            output_tokens: 1,
        },
        raw: None,
    }]));
    let store = Arc::new(MemoryAssistantAgentStore::new());
    let svc = turn_service(
        model,
        tools,
        store.clone(),
        Arc::new(MemoryAuditSink::new()),
    );
    let authority = test_authority_with_tools("u1", Audience::Operator, &["orders.refund"]);
    let accept = svc
        .start_turn(input(authority.clone(), "conv-cancel", "refund"))
        .await
        .expect("start");
    assert_eq!(accept.status, AgentRunStatus::AwaitingApproval);
    svc.cancel(authority, &accept.run_id).await.expect("cancel");
    let outcome = svc
        .resume_run(&accept.run_id, "cancel-owner")
        .await
        .expect("resume after cancel");
    assert!(matches!(outcome, forge_agent::DriverOutcome::Cancelled));
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    let scope = forge_contracts::capability::TenantScope::default_tenant().scope_key();
    let (_, state) = store
        .load_run_state("u1", &scope, &accept.run_id)
        .await
        .unwrap()
        .expect("run");
    assert_eq!(state.status, AgentRunStatus::Cancelled);
}

/// Matrix id `mixed-batch-approval`: reads run before write pauses.
#[tokio::test]
async fn matrix_case_mixed_batch_approval() {
    let read_hits = Arc::new(AtomicUsize::new(0));
    let write_hits = Arc::new(AtomicUsize::new(0));
    let (read_def, read_handler) = read_tool("docs.read", Arc::clone(&read_hits));
    let read_schema = read_def.schema.clone();
    let (write_schema, mut tools) = tool_with_approval(
        "orders.refund",
        AgentApprovalPolicy::ConfirmByActor,
        "Mutating",
        Arc::clone(&write_hits),
    );
    tools.register(read_def, read_handler);
    let read_call = pending(&read_schema, 1, "read-mix");
    let write_call = pending(&write_schema, 1, "write-mix");
    let model = Arc::new(ScriptedModel::new(vec![ModelResponse {
        message: AgentMessage::assistant_with_calls(
            "mixed",
            vec![read_call.clone(), write_call.clone()],
        ),
        tool_calls: vec![read_call, write_call],
        usage: TokenUsage {
            input_tokens: 1,
            output_tokens: 1,
        },
        raw: None,
    }]));
    let svc = turn_service(
        model,
        tools,
        Arc::new(MemoryAssistantAgentStore::new()),
        Arc::new(MemoryAuditSink::new()),
    );
    let authority =
        test_authority_with_tools("u1", Audience::Operator, &["docs.read", "orders.refund"]);
    let accept = svc
        .start_turn(input(authority, "conv-mix", "mixed"))
        .await
        .expect("start");
    assert_eq!(accept.status, AgentRunStatus::AwaitingApproval);
    assert_eq!(read_hits.load(Ordering::SeqCst), 1, "read should complete");
    assert_eq!(write_hits.load(Ordering::SeqCst), 0, "write must wait");
}

/// Matrix id `customer-tool-isolation`: operator-only tool never executes.
#[tokio::test]
async fn matrix_case_customer_tool_isolation() {
    let hits = Arc::new(AtomicUsize::new(0));
    let (read_def, read_handler) = read_tool("orders.read", Arc::clone(&hits));
    let (op_def, op_handler) = read_tool("payment.refund", Arc::clone(&hits));
    let op_schema = op_def.schema.clone();
    let mut tools = ToolRegistry::new();
    tools.register(read_def, read_handler);
    tools.register(op_def, op_handler);
    let call = pending(&op_schema, 1, "op-only");
    let model = Arc::new(ScriptedModel::new(vec![
        ModelResponse {
            message: AgentMessage::assistant_with_calls("try refund", vec![call.clone()]),
            tool_calls: vec![call],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        },
        ModelResponse {
            message: AgentMessage::assistant("ok"),
            tool_calls: vec![],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        },
    ]));
    let svc = turn_service(
        model,
        tools,
        Arc::new(MemoryAssistantAgentStore::new()),
        Arc::new(MemoryAuditSink::new()),
    );
    let mut authority = test_authority_with_tools("cust-1", Audience::Customer, &["orders.read"]);
    authority.permissions = vec!["orders.read".into()];
    let result = svc
        .start_turn(input(authority, "conv-cust", "refund?"))
        .await;
    assert!(
        result.is_err()
            || matches!(
                result.as_ref().map(|a| a.status),
                Ok(AgentRunStatus::Failed | AgentRunStatus::Done)
            ),
        "operator-only tool must fail closed for customer, got {result:?}"
    );
    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "operator tool must not execute for customer"
    );
}

#[tokio::test]
async fn approval_submit_does_not_execute_tools() {
    run_reject_write_case().await;
}

async fn run_reject_write_case() {
    let hits = Arc::new(AtomicUsize::new(0));
    let schema = ToolSchema::from_parts(
        "orders.refund",
        "refund",
        json!({"type":"object","properties":{},"additionalProperties":false}),
        None,
        ToolOrigin::BuiltIn {
            name: "orders.refund".into(),
        },
        AgentApprovalPolicy::ConfirmByActor,
        "orders.refund",
        "Mutating",
        "LocalKey",
    );
    let def = ToolDefinition::from_schema(
        schema.clone(),
        "orders.refund",
        IdempotencySupport::LocalKey,
    );
    let mut tools = ToolRegistry::new();
    tools.register(
        def,
        Arc::new(CountingHandler {
            name: "orders.refund".into(),
            hits: Arc::clone(&hits),
        }),
    );

    let call = pending(&schema, 1, "refund-1");
    let model = Arc::new(ScriptedModel::new(vec![ModelResponse {
        message: AgentMessage::assistant_with_calls("need refund", vec![call.clone()]),
        tool_calls: vec![call.clone()],
        usage: TokenUsage {
            input_tokens: 1,
            output_tokens: 1,
        },
        raw: None,
    }]));

    let store = Arc::new(MemoryAssistantAgentStore::new());
    let audit = Arc::new(MemoryAuditSink::new());
    let svc = turn_service(model, tools, store.clone(), audit);
    let authority = test_authority_with_tools("u1", Audience::Operator, &["orders.refund"]);
    let TurnAccept { run_id, status, .. } = svc
        .start_turn(input(authority.clone(), "conv-2", "refund please"))
        .await
        .expect("start");
    assert_eq!(status, AgentRunStatus::AwaitingApproval);
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    svc.submit_approval(
        authority.clone(),
        &run_id,
        call.tool_call_key.clone(),
        ApprovalDecision::Denied,
        Some("no".into()),
    )
    .await
    .expect("deny");
    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "approval submit must not execute"
    );
}

fn tool_with_approval(
    name: &str,
    approval: AgentApprovalPolicy,
    effect: &str,
    hits: Arc<AtomicUsize>,
) -> (ToolSchema, ToolRegistry) {
    let schema = ToolSchema::from_parts(
        name,
        format!("fixture {name}"),
        json!({"type":"object","properties":{},"additionalProperties":false}),
        None,
        ToolOrigin::BuiltIn {
            name: name.to_string(),
        },
        approval,
        name,
        effect,
        "LocalKey",
    );
    let def = ToolDefinition::from_schema(schema.clone(), name, IdempotencySupport::LocalKey);
    let mut tools = ToolRegistry::new();
    tools.register(
        def,
        Arc::new(CountingHandler {
            name: name.into(),
            hits,
        }),
    );
    (schema, tools)
}

#[tokio::test]
async fn durable_events_cover_approval_tool_and_terminal() {
    run_durable_events_case().await;
}

async fn run_durable_events_case() {
    let hits = Arc::new(AtomicUsize::new(0));
    let (schema, tools) = tool_with_approval(
        "orders.refund",
        AgentApprovalPolicy::ConfirmByActor,
        "Mutating",
        Arc::clone(&hits),
    );
    let call = pending(&schema, 1, "refund-events");
    let model = Arc::new(ScriptedModel::new(vec![
        ModelResponse {
            message: AgentMessage::assistant_with_calls("need refund", vec![call.clone()]),
            tool_calls: vec![call.clone()],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        },
        ModelResponse {
            message: AgentMessage::assistant("done"),
            tool_calls: vec![],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        },
    ]));
    let store = Arc::new(MemoryAssistantAgentStore::new());
    let svc = turn_service(
        model,
        tools,
        store.clone(),
        Arc::new(MemoryAuditSink::new()),
    );
    let authority = test_authority_with_tools("u1", Audience::Operator, &["orders.refund"]);
    let accept = svc
        .start_turn(input(authority.clone(), "conv-events", "refund"))
        .await
        .unwrap();
    assert_eq!(accept.status, AgentRunStatus::AwaitingApproval);
    svc.submit_approval(
        authority,
        &accept.run_id,
        call.tool_call_key.clone(),
        ApprovalDecision::Approved,
        None,
    )
    .await
    .unwrap();
    svc.resume_run(&accept.run_id, "owner-events")
        .await
        .unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    let scope = forge_contracts::capability::TenantScope::default_tenant().scope_key();
    let events = store
        .events_after("u1", &scope, &accept.run_id, 0, 100)
        .await
        .unwrap();
    let has = |f: fn(&AssistantRunEventKind) -> bool| events.iter().any(|e| f(&e.kind));
    assert!(has(|k| matches!(k, AssistantRunEventKind::RunStarted)));
    assert!(has(|k| matches!(
        k,
        AssistantRunEventKind::MessageStarted { .. }
    )));
    assert!(has(|k| matches!(
        k,
        AssistantRunEventKind::ApprovalRequired { .. }
    )));
    assert!(has(|k| matches!(
        k,
        AssistantRunEventKind::ApprovalDecided { approved: true, .. }
    )));
    assert!(has(|k| matches!(
        k,
        AssistantRunEventKind::ToolCallStarted { .. }
    )));
    assert!(has(|k| matches!(
        k,
        AssistantRunEventKind::ToolResult { .. }
    )));
    assert!(has(|k| matches!(k, AssistantRunEventKind::RunFinished)));
    // Sequence is contiguous and unique.
    let seqs: Vec<u64> = events.iter().map(|e| e.seq).collect();
    let expected: Vec<u64> = (1..=seqs.len() as u64).collect();
    assert_eq!(seqs, expected);
}

#[tokio::test]
async fn audit_writes_pre_and_post_without_raw_arguments() {
    let hits = Arc::new(AtomicUsize::new(0));
    let (def, handler) = read_tool("docs.read", Arc::clone(&hits));
    let schema = def.schema.clone();
    let mut tools = ToolRegistry::new();
    tools.register(def, handler);
    let call = pending(&schema, 1, "read-1");
    let model = Arc::new(ScriptedModel::new(vec![
        ModelResponse {
            message: AgentMessage::assistant_with_calls("read", vec![call.clone()]),
            tool_calls: vec![call],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        },
        ModelResponse {
            message: AgentMessage::assistant("ok"),
            tool_calls: vec![],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        },
    ]));
    let store = Arc::new(MemoryAssistantAgentStore::new());
    let audit = Arc::new(MemoryAuditSink::new());
    let svc = turn_service(model, tools, store, audit.clone());
    let authority = test_authority_with_tools("u1", Audience::Operator, &["docs.read"]);
    svc.start_turn(input(authority, "conv-audit", "read"))
        .await
        .unwrap();
    let rows = audit.rows();
    assert!(rows.len() >= 2, "expected pre and post audit rows");
    let pre = rows
        .iter()
        .find(|r| r.result_hash.is_none())
        .expect("pre-call row");
    assert!(!pre.arguments_hash.is_empty());
    assert!(!pre.arguments_hash.contains('{'));
    assert!(rows.iter().any(|r| r.result_hash.is_some()));
}

#[tokio::test]
async fn pre_call_audit_failure_blocks_handler() {
    run_pre_call_audit_failure_case().await;
}

async fn run_pre_call_audit_failure_case() {
    let hits = Arc::new(AtomicUsize::new(0));
    let (def, handler) = read_tool("docs.read", Arc::clone(&hits));
    let schema = def.schema.clone();
    let mut tools = ToolRegistry::new();
    tools.register(def, handler);
    let call = pending(&schema, 1, "read-blocked");
    let model = Arc::new(ScriptedModel::new(vec![
        ModelResponse {
            message: AgentMessage::assistant_with_calls("read", vec![call.clone()]),
            tool_calls: vec![call],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        },
        ModelResponse {
            message: AgentMessage::assistant("ok"),
            tool_calls: vec![],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        },
    ]));
    let audit = Arc::new(MemoryAuditSink::new());
    audit.set_fail_pre_call(true);
    let svc = turn_service(
        model,
        tools,
        Arc::new(MemoryAssistantAgentStore::new()),
        audit,
    );
    let authority = test_authority_with_tools("u1", Audience::Operator, &["docs.read"]);
    svc.start_turn(input(authority, "conv-audit-block", "read"))
        .await
        .unwrap();
    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "pre-call audit failure must block the handler"
    );
}

#[tokio::test]
async fn destructive_requires_independent_reviewer() {
    run_destructive_independent_review_case().await;
}

async fn run_destructive_independent_review_case() {
    let hits = Arc::new(AtomicUsize::new(0));
    let (schema, tools) = tool_with_approval(
        "orders.purge",
        AgentApprovalPolicy::IndependentReview,
        "Destructive",
        Arc::clone(&hits),
    );
    let call = pending(&schema, 1, "purge-1");
    let model = Arc::new(ScriptedModel::new(vec![
        ModelResponse {
            message: AgentMessage::assistant_with_calls("purge", vec![call.clone()]),
            tool_calls: vec![call.clone()],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        },
        ModelResponse {
            message: AgentMessage::assistant("done"),
            tool_calls: vec![],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        },
    ]));
    let svc = turn_service(
        model,
        tools,
        Arc::new(MemoryAssistantAgentStore::new()),
        Arc::new(MemoryAuditSink::new()),
    );
    let owner = test_authority_with_tools("u1", Audience::Operator, &["orders.purge"]);
    let accept = svc
        .start_turn(input(owner.clone(), "conv-purge", "purge"))
        .await
        .unwrap();
    assert_eq!(accept.status, AgentRunStatus::AwaitingApproval);

    let owner_decision = svc
        .submit_approval(
            owner,
            &accept.run_id,
            call.tool_call_key.clone(),
            ApprovalDecision::Approved,
            None,
        )
        .await;
    assert!(
        matches!(
            owner_decision,
            Err(forge_assistant::AssistantTurnError::Forbidden)
        ),
        "run owner must not self-approve a destructive call"
    );

    let mut reviewer = test_authority_with_tools("reviewer", Audience::Operator, &["orders.purge"]);
    reviewer
        .permissions
        .push(forge_assistant::PERMISSION_APPROVAL_REVIEW.into());
    svc.submit_approval(
        reviewer,
        &accept.run_id,
        call.tool_call_key.clone(),
        ApprovalDecision::Approved,
        None,
    )
    .await
    .expect("independent reviewer may approve");
    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "approval alone executes nothing"
    );
    svc.resume_run(&accept.run_id, "reviewer-owner")
        .await
        .unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn page_context_is_user_role_data() {
    run_page_context_user_role_case().await;
}

async fn run_page_context_user_role_case() {
    let model = Arc::new(ScriptedModel::new(vec![ModelResponse {
        message: AgentMessage::assistant("ok"),
        tool_calls: vec![],
        usage: TokenUsage {
            input_tokens: 1,
            output_tokens: 1,
        },
        raw: None,
    }]));
    let store = Arc::new(MemoryAssistantAgentStore::new());
    let svc = turn_service(
        model,
        ToolRegistry::new(),
        store.clone(),
        Arc::new(MemoryAuditSink::new()),
    );
    let authority = test_authority_with_tools("u1", Audience::Operator, &[]);
    let accept = svc
        .start_turn(forge_assistant::TurnInput {
            authority,
            conversation_id: "conv-ctx".into(),
            message: "hi".into(),
            tenant_product_id: None,
            page_context: Some(AssistantPageContext {
                route: "/admin/orders".into(),
                resource_id: None,
                record_id: None,
                filters: Default::default(),
                selection: None,
            }),
            system_prompt: "test-system".into(),
            client_turn_id: None,
            append_user: true,
        })
        .await
        .unwrap();
    let (_, state, _, _, _) = store.resolve_run(&accept.run_id).await.unwrap().unwrap();
    let ctx = state
        .messages
        .iter()
        .find(|m| m.content.contains("Page context"))
        .expect("page context message");
    assert_eq!(
        ctx.role,
        AgentRole::User,
        "page context must not be a system message"
    );
}

#[tokio::test]
async fn resumable_query_excludes_terminal_and_live_lease() {
    let store = Arc::new(MemoryAssistantAgentStore::new());
    let model = Arc::new(ScriptedModel::new(vec![ModelResponse {
        message: AgentMessage::assistant("done"),
        tool_calls: vec![],
        usage: TokenUsage {
            input_tokens: 1,
            output_tokens: 1,
        },
        raw: None,
    }]));
    let svc = turn_service(
        model,
        ToolRegistry::new(),
        store.clone(),
        Arc::new(MemoryAuditSink::new()),
    );
    let authority = test_authority_with_tools("u1", Audience::Operator, &["orders.refund"]);
    let done = svc
        .start_turn(input(authority.clone(), "conv-res-done", "hi"))
        .await
        .expect("done turn");
    assert_eq!(done.status, AgentRunStatus::Done);

    let hits = Arc::new(AtomicUsize::new(0));
    let (schema, tools) = tool_with_approval(
        "orders.refund",
        AgentApprovalPolicy::ConfirmByActor,
        "Mutating",
        Arc::clone(&hits),
    );
    let call = pending(&schema, 1, "refund-r");
    let model2 = Arc::new(ScriptedModel::new(vec![
        ModelResponse {
            message: AgentMessage::assistant_with_calls("need", vec![call.clone()]),
            tool_calls: vec![call.clone()],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        },
        ModelResponse {
            message: AgentMessage::assistant("after"),
            tool_calls: vec![],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        },
    ]));
    let svc2 = turn_service(
        model2,
        tools,
        store.clone(),
        Arc::new(MemoryAuditSink::new()),
    );
    let paused = svc2
        .start_turn(input(authority.clone(), "conv-res-pause", "refund"))
        .await
        .expect("pause");
    assert_eq!(paused.status, AgentRunStatus::AwaitingApproval);
    svc2.submit_approval(
        authority,
        &paused.run_id,
        call.tool_call_key.clone(),
        ApprovalDecision::Approved,
        None,
    )
    .await
    .expect("approve");
    // After approve without resume: awaiting tools, no live lease.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let resumable = store.list_resumable_runs(now, 0, 32).await.expect("list");
    assert!(
        resumable.contains(&paused.run_id),
        "approved awaiting-tools run must be resumable: {resumable:?}"
    );
    assert!(
        !resumable.contains(&done.run_id),
        "terminal run must not be listed"
    );

    let lease = store
        .acquire_lease("tenant:default", &paused.run_id, "live-owner", 60)
        .await
        .expect("acquire live lease");
    let with_lease = store
        .list_resumable_runs(now, 0, 32)
        .await
        .expect("list with lease");
    assert!(
        !with_lease.contains(&paused.run_id),
        "live-leased run must not be listed: {with_lease:?}"
    );
    store.release_lease(&lease).await.expect("release");
}

#[tokio::test]
async fn orphaned_awaiting_tools_resumes() {
    let hits = Arc::new(AtomicUsize::new(0));
    let (schema, tools) = tool_with_approval(
        "orders.refund",
        AgentApprovalPolicy::ConfirmByActor,
        "Mutating",
        Arc::clone(&hits),
    );
    let call = pending(&schema, 1, "refund-orphan");
    let model = Arc::new(ScriptedModel::new(vec![
        ModelResponse {
            message: AgentMessage::assistant_with_calls("need", vec![call.clone()]),
            tool_calls: vec![call.clone()],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        },
        ModelResponse {
            message: AgentMessage::assistant("done after tool"),
            tool_calls: vec![],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        },
    ]));
    let store = Arc::new(MemoryAssistantAgentStore::new());
    let svc = turn_service(
        model,
        tools,
        store.clone(),
        Arc::new(MemoryAuditSink::new()),
    );
    let authority = test_authority_with_tools("u1", Audience::Operator, &["orders.refund"]);
    let accept = svc
        .start_turn(input(authority.clone(), "conv-orphan", "refund"))
        .await
        .expect("start");
    assert_eq!(accept.status, AgentRunStatus::AwaitingApproval);
    svc.submit_approval(
        authority,
        &accept.run_id,
        call.tool_call_key.clone(),
        ApprovalDecision::Approved,
        None,
    )
    .await
    .expect("approve");
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    let outcome = svc
        .resume_run(&accept.run_id, "recovery:test:orphan")
        .await
        .expect("resume");
    assert!(matches!(outcome, forge_agent::DriverOutcome::Finished));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn conversation_history_is_replayed_on_second_turn() {
    let model = Arc::new(ScriptedModel::new(vec![
        ModelResponse {
            message: AgentMessage::assistant("first-reply"),
            tool_calls: vec![],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        },
        ModelResponse {
            message: AgentMessage::assistant("second-reply"),
            tool_calls: vec![],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        },
    ]));
    let store = Arc::new(MemoryAssistantAgentStore::new());
    let svc = turn_service(
        model.clone(),
        ToolRegistry::new(),
        store,
        Arc::new(MemoryAuditSink::new()),
    );
    let authority = test_authority_with_tools("u1", Audience::Operator, &[]);
    svc.start_turn(input(authority.clone(), "conv-hist", "first-user"))
        .await
        .expect("turn1");
    svc.start_turn(input(authority, "conv-hist", "second-user"))
        .await
        .expect("turn2");
    let requests = model.requests.lock().expect("poison").clone();
    assert_eq!(requests.len(), 2);
    let second = &requests[1];
    let texts: Vec<_> = second.messages.iter().map(|m| m.content.as_str()).collect();
    assert!(
        texts.contains(&"first-user"),
        "second turn must see first user message: {texts:?}"
    );
    assert!(
        texts.contains(&"first-reply"),
        "second turn must see first assistant reply: {texts:?}"
    );
    assert!(
        texts.contains(&"second-user"),
        "second turn must include current user message: {texts:?}"
    );
}

#[tokio::test]
async fn turn_model_request_carries_profile_instructions() {
    let model = Arc::new(ScriptedModel::new(vec![ModelResponse {
        message: AgentMessage::assistant("ok"),
        tool_calls: vec![],
        usage: TokenUsage {
            input_tokens: 1,
            output_tokens: 1,
        },
        raw: None,
    }]));
    let store = Arc::new(MemoryAssistantAgentStore::new());
    let svc = turn_service(
        model.clone(),
        ToolRegistry::new(),
        store,
        Arc::new(MemoryAuditSink::new()),
    );
    let authority = test_authority_with_tools("u1", Audience::Operator, &[]);
    svc.start_turn(forge_assistant::TurnInput {
        authority,
        conversation_id: "conv-sys".into(),
        message: "hi".into(),
        tenant_product_id: None,
        page_context: None,
        system_prompt: "PROFILE_INSTRUCTIONS".into(),
        client_turn_id: None,
        append_user: true,
    })
    .await
    .expect("turn");
    let system = model.last_system.lock().expect("poison").clone();
    assert_eq!(system.as_deref(), Some("PROFILE_INSTRUCTIONS"));
}

#[tokio::test]
async fn accept_turn_dedupes_on_client_turn_id() {
    let store = Arc::new(MemoryAssistantAgentStore::new());
    let model = Arc::new(ScriptedModel::new(vec![ModelResponse {
        message: AgentMessage::assistant("ok"),
        tool_calls: vec![],
        usage: TokenUsage {
            input_tokens: 1,
            output_tokens: 1,
        },
        raw: None,
    }]));
    let svc = turn_service(
        model,
        ToolRegistry::new(),
        store.clone(),
        Arc::new(MemoryAuditSink::new()),
    );
    let authority = test_authority_with_tools("u1", Audience::Operator, &[]);
    let mut first = input(authority.clone(), "dedupe-conv", "hello");
    first.client_turn_id = Some("ct-1".into());
    let a1 = svc.accept_turn(first).await.expect("first accept");

    // Active run would normally conflict; same client_turn_id must replay.
    let mut second = input(authority, "dedupe-conv", "hello again");
    second.client_turn_id = Some("ct-1".into());
    let a2 = svc.accept_turn(second).await.expect("dedupe accept");
    assert_eq!(a1.run_id, a2.run_id);
    assert!(store.resolve_run(&a1.run_id).await.unwrap().is_some());
}

#[tokio::test]
async fn retention_sweep_tombstones_due_terminal_runs() {
    let store = Arc::new(MemoryAssistantAgentStore::new());
    let model = Arc::new(ScriptedModel::new(vec![ModelResponse {
        message: AgentMessage::assistant("done"),
        tool_calls: vec![],
        usage: TokenUsage {
            input_tokens: 1,
            output_tokens: 1,
        },
        raw: None,
    }]));
    let svc = turn_service(
        model,
        ToolRegistry::new(),
        store.clone(),
        Arc::new(MemoryAuditSink::new()),
    );
    let authority = test_authority_with_tools("u1", Audience::Operator, &[]);
    let scope = authority.tenant.scope_key();
    let accept = svc
        .start_turn(input(authority.clone(), "ret-conv", "hi"))
        .await
        .expect("turn");
    assert_eq!(accept.status, AgentRunStatus::Done);
    store.set_run_updated_at(&accept.run_id, 1);

    let due = store.list_due_terminal(100, 10).await.expect("due");
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].1.run_id, accept.run_id);

    store
        .retain_terminal("u1", &scope, &accept.run_id, true)
        .await
        .expect("retain");
    assert!(store.has_tombstone(&accept.run_id).await.unwrap());
    let loaded = store
        .load_run_state("u1", &scope, &accept.run_id)
        .await
        .unwrap()
        .expect("cleared shell remains");
    assert!(loaded.1.messages.is_empty());
    let msgs = store
        .load_recent_messages("u1", &scope, "ret-conv", 50)
        .await
        .unwrap();
    assert!(
        msgs.iter()
            .all(|m| m.run_id.as_deref() != Some(accept.run_id.as_str())),
        "messages for tombstoned run must be gone"
    );
    assert!(store.list_due_terminal(100, 10).await.unwrap().is_empty());
}

struct SlowHandler;

impl ToolHandler for SlowHandler {
    fn invoke<'a>(&'a self, _ctx: ToolContext<'a>) -> ToolFuture<'a> {
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            Ok(json!({ "ok": true }))
        })
    }
}

#[tokio::test]
async fn outcome_unknown_commits_terminal_and_clears_active() {
    let schema = ToolSchema::from_parts(
        "slow.tool",
        "fixture slow tool",
        json!({"type":"object","properties":{},"additionalProperties":false}),
        None,
        ToolOrigin::BuiltIn {
            name: "slow.tool".into(),
        },
        AgentApprovalPolicy::None,
        "slow.tool",
        "ReadOnly",
        "LocalKey",
    );
    let mut tools = ToolRegistry::new();
    tools.register(
        ToolDefinition::from_schema(schema.clone(), "slow.tool", IdempotencySupport::Unsupported),
        Arc::new(SlowHandler),
    );

    let call = pending(&schema, 1, "slow-1");
    let model = Arc::new(ScriptedModel::new(vec![ModelResponse {
        message: AgentMessage::assistant_with_calls("calling", vec![call.clone()]),
        tool_calls: vec![call],
        usage: TokenUsage {
            input_tokens: 1,
            output_tokens: 1,
        },
        raw: None,
    }]));
    let store = Arc::new(MemoryAssistantAgentStore::new());
    let mut svc = turn_service(
        model,
        tools,
        store.clone(),
        Arc::new(MemoryAuditSink::new()),
    );
    svc.limits.tool_timeout = Duration::from_millis(10);
    let authority = test_authority_with_tools("u1", Audience::Operator, &["slow.tool"]);
    let accept = svc
        .start_turn(input(authority, "conv-outcome-unknown", "go"))
        .await
        .expect("turn");
    assert_eq!(accept.status, AgentRunStatus::OutcomeUnknown);

    let scope = forge_contracts::capability::TenantScope::default_tenant().scope_key();
    let thread = store
        .load_thread("u1", &scope, Audience::Operator, &accept.conversation_id)
        .await
        .unwrap()
        .expect("thread");
    assert!(
        thread.active_run_id.is_none(),
        "outcome_unknown must clear active_run_id"
    );

    let events = store
        .events_after("u1", &scope, &accept.run_id, 0, 100)
        .await
        .unwrap();
    let terminals: Vec<_> = events
        .iter()
        .filter(|ev| {
            matches!(
                ev.kind,
                AssistantRunEventKind::RunFinished
                    | AssistantRunEventKind::RunCancelled
                    | AssistantRunEventKind::RunFailed { .. }
            )
        })
        .collect();
    assert_eq!(terminals.len(), 1, "exactly one terminal event");
    assert!(matches!(
        &terminals[0].kind,
        AssistantRunEventKind::RunFailed { code, .. } if code == "outcome_unknown"
    ));
    assert!(
        store
            .list_resumable_runs(0, 0, 100)
            .await
            .unwrap()
            .is_empty(),
        "automatic recovery must not select outcome_unknown"
    );
}
