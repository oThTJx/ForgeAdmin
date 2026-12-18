//! Phase 0 walking skeleton (Checkpoint E).
//!
//! System + history -> streamed deltas -> approval -> reconnect from lastSeq ->
//! drop worker -> new service over the same store -> resume -> one terminal
//! event, no duplicate messages.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use forge_agent::{
    AgentApprovalPolicy, AgentMessage, IdempotencySupport, MemoryModelAttemptStore, ModelFuture,
    ModelGateway, ModelRequest, ModelResponse, ModelTurnEvent, ModelTurnStream, PendingToolCall,
    StreamingModelGateway, TokenUsage, ToolCallKey, ToolContext, ToolDefinition, ToolFuture,
    ToolHandler, ToolOrigin, ToolRegistry, ToolSchema,
};
use forge_assistant::{
    AssistantAgentStore, AssistantAuthority, AssistantRunEventKind, AssistantTurnService, Audience,
    MemoryAssistantAgentStore, MemoryAuditSink, TenantScope, TurnInput,
};
use forge_contracts::agent::{AgentRunStatus, ApprovalDecision};
use futures_util::stream;
use serde_json::json;

fn authority(tools: &[&str]) -> AssistantAuthority {
    AssistantAuthority {
        actor_user_id: "u1".into(),
        tenant: TenantScope::default_tenant(),
        permission_version: 1,
        permissions: vec!["*".into()],
        allowed_tools: tools.iter().map(|t| (*t).to_string()).collect(),
        profile_id: "operator".into(),
        audience: Audience::Operator,
    }
}

fn input(authority: AssistantAuthority, conv: &str, msg: &str, system: &str) -> TurnInput {
    TurnInput {
        authority,
        conversation_id: conv.into(),
        message: msg.into(),
        tenant_product_id: None,
        page_context: None,
        system_prompt: system.into(),
        client_turn_id: None,
        append_user: true,
    }
}

struct ScriptedStreamModel {
    rounds: std::sync::Mutex<Vec<(Vec<String>, ModelResponse)>>,
    requests: std::sync::Mutex<Vec<ModelRequest>>,
}

impl ScriptedStreamModel {
    fn new(rounds: Vec<(Vec<String>, ModelResponse)>) -> Self {
        Self {
            rounds: std::sync::Mutex::new(rounds),
            requests: std::sync::Mutex::new(Vec::new()),
        }
    }
}

impl ModelGateway for ScriptedStreamModel {
    fn complete<'a>(&'a self, request: &'a ModelRequest) -> ModelFuture<'a> {
        Box::pin(async move {
            self.requests.lock().expect("poison").push(request.clone());
            let mut guard = self.rounds.lock().expect("poison");
            let (_deltas, response) = guard.remove(0);
            Ok(response)
        })
    }
}

impl StreamingModelGateway for ScriptedStreamModel {
    fn stream_complete<'a>(&'a self, request: &'a ModelRequest) -> ModelTurnStream<'a> {
        self.requests.lock().expect("poison").push(request.clone());
        let (deltas, response) = self.rounds.lock().expect("poison").remove(0);
        let mut events: Vec<Result<ModelTurnEvent, forge_contracts::agent::AgentContractError>> =
            deltas
                .into_iter()
                .map(|text| Ok(ModelTurnEvent::TextDelta { text }))
                .collect();
        events.push(Ok(ModelTurnEvent::Completed(response)));
        Box::pin(stream::iter(events))
    }
}

struct CountingHandler {
    hits: Arc<AtomicUsize>,
}

impl ToolHandler for CountingHandler {
    fn invoke<'a>(&'a self, _ctx: ToolContext<'a>) -> ToolFuture<'a> {
        let hits = Arc::clone(&self.hits);
        Box::pin(async move {
            hits.fetch_add(1, Ordering::SeqCst);
            Ok(json!({ "ok": true }))
        })
    }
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
async fn walking_skeleton_system_history_deltas_approval_resume() {
    let hits = Arc::new(AtomicUsize::new(0));
    let schema = ToolSchema::from_parts(
        "orders.refund",
        "fixture refund",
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
    let mut tools = ToolRegistry::new();
    tools.register(
        ToolDefinition::from_schema(
            schema.clone(),
            "orders.refund",
            IdempotencySupport::LocalKey,
        ),
        Arc::new(CountingHandler {
            hits: Arc::clone(&hits),
        }),
    );

    let call = pending(&schema, 1, "refund-e2e");
    let model = Arc::new(ScriptedStreamModel::new(vec![
        (
            vec!["Hel".into(), "lo".into()],
            ModelResponse {
                message: AgentMessage::assistant("Hello"),
                tool_calls: vec![],
                usage: TokenUsage {
                    input_tokens: 1,
                    output_tokens: 1,
                },
                raw: None,
            },
        ),
        (
            vec!["Need ".into(), "confirm".into()],
            ModelResponse {
                message: AgentMessage::assistant_with_calls("Need confirm", vec![call.clone()]),
                tool_calls: vec![call.clone()],
                usage: TokenUsage {
                    input_tokens: 1,
                    output_tokens: 1,
                },
                raw: None,
            },
        ),
        (
            vec![],
            ModelResponse {
                message: AgentMessage::assistant("refunded"),
                tool_calls: vec![],
                usage: TokenUsage {
                    input_tokens: 1,
                    output_tokens: 1,
                },
                raw: None,
            },
        ),
    ]));

    let store: Arc<dyn AssistantAgentStore> = Arc::new(MemoryAssistantAgentStore::new());
    let attempts: Arc<dyn forge_contracts::agent::ModelAttemptStore> =
        Arc::new(MemoryModelAttemptStore::new());
    let audit: Arc<dyn forge_assistant::AssistantAuditSink> = Arc::new(MemoryAuditSink::new());
    let svc = AssistantTurnService::new(
        Arc::clone(&model) as Arc<dyn StreamingModelGateway>,
        tools.clone(),
        Arc::clone(&store),
        Arc::clone(&audit),
        Arc::clone(&attempts),
    );
    let auth = authority(&["orders.refund"]);

    let first = svc
        .start_turn(input(auth.clone(), "conv-e2e", "hi", "SYSTEM_SKELETON"))
        .await
        .expect("turn1");
    assert_eq!(first.status, AgentRunStatus::Done);
    let reqs = model.requests.lock().expect("poison").clone();
    assert_eq!(reqs[0].system.as_deref(), Some("SYSTEM_SKELETON"));

    let scope = TenantScope::default_tenant().scope_key();
    let turn1_events = store
        .events_after("u1", &scope, &first.run_id, 0, 100)
        .await
        .expect("events1");
    let deltas: Vec<_> = turn1_events
        .iter()
        .filter(|e| matches!(e.kind, AssistantRunEventKind::TextDelta { .. }))
        .collect();
    assert_eq!(deltas.len(), 2, "two streamed deltas expected");
    let last_seq = turn1_events.iter().map(|e| e.seq).max().unwrap_or(0);
    let after = store
        .events_after("u1", &scope, &first.run_id, last_seq, 100)
        .await
        .expect("reconnect");
    assert!(
        after.is_empty(),
        "reconnect from lastSeq must not replay deltas"
    );

    let paused = svc
        .start_turn(input(
            auth.clone(),
            "conv-e2e",
            "refund please",
            "SYSTEM_SKELETON",
        ))
        .await
        .expect("turn2");
    assert_eq!(paused.status, AgentRunStatus::AwaitingApproval);
    let reqs = model.requests.lock().expect("poison").clone();
    let hist_texts: Vec<_> = reqs[1]
        .messages
        .iter()
        .map(|m| m.content.as_str())
        .collect();
    assert!(
        hist_texts.contains(&"hi"),
        "history must include first user turn: {hist_texts:?}"
    );
    assert!(
        hist_texts.contains(&"Hello"),
        "history must include first assistant reply: {hist_texts:?}"
    );

    drop(svc);
    let svc2 = AssistantTurnService::new(
        Arc::clone(&model) as Arc<dyn StreamingModelGateway>,
        tools,
        Arc::clone(&store),
        audit,
        attempts,
    );

    svc2.submit_approval(
        auth,
        &paused.run_id,
        call.tool_call_key.clone(),
        ApprovalDecision::Approved,
        None,
    )
    .await
    .expect("approve");
    let outcome = svc2
        .resume_run(&paused.run_id, "recovery:e2e:resume")
        .await
        .expect("resume");
    assert!(matches!(outcome, forge_agent::DriverOutcome::Finished));
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    let events = store
        .events_after("u1", &scope, &paused.run_id, 0, 200)
        .await
        .expect("events2");
    let terminals: Vec<_> = events
        .iter()
        .filter(|e| {
            matches!(
                e.kind,
                AssistantRunEventKind::RunFinished
                    | AssistantRunEventKind::RunCancelled
                    | AssistantRunEventKind::RunFailed { .. }
            )
        })
        .collect();
    assert_eq!(
        terminals.len(),
        1,
        "exactly one terminal event expected: {:?}",
        terminals
            .iter()
            .map(|e| format!("{:?}", e.kind))
            .collect::<Vec<_>>()
    );
    assert!(matches!(
        terminals[0].kind,
        AssistantRunEventKind::RunFinished
    ));

    let messages = store
        .load_recent_messages("u1", &scope, "conv-e2e", 100)
        .await
        .expect("messages");
    let mut seen = std::collections::BTreeSet::new();
    for msg in &messages {
        let key = format!("{}:{:?}:{}", msg.message_seq, msg.role, msg.payload);
        assert!(
            seen.insert(key.clone()),
            "duplicate conversation message: {key}"
        );
    }
    let blob = serde_json::to_string(&messages).expect("json");
    assert!(
        blob.contains("refunded"),
        "conversation must contain final assistant text: {blob}"
    );
}

#[tokio::test]
async fn run_metadata_carries_the_tenant_product_for_metering() {
    let model = Arc::new(ScriptedStreamModel::new(vec![(
        vec!["ok".into()],
        ModelResponse {
            message: AgentMessage::assistant("ok"),
            tool_calls: vec![],
            usage: TokenUsage {
                input_tokens: 0,
                output_tokens: 0,
            },
            raw: None,
        },
    )]));
    let store: Arc<dyn AssistantAgentStore> = Arc::new(MemoryAssistantAgentStore::new());
    let svc = AssistantTurnService::new(
        Arc::clone(&model) as Arc<dyn StreamingModelGateway>,
        ToolRegistry::new(),
        Arc::clone(&store),
        Arc::new(MemoryAuditSink::new()),
        Arc::new(MemoryModelAttemptStore::new()),
    );
    let mut req = input(authority(&[]), "conv-meta", "hi", "S");
    req.tenant_product_id = Some("acme:mall".into());
    let accept = svc.start_turn(req).await.expect("turn");
    let scope = TenantScope::default_tenant().scope_key();
    let (_, state) = store
        .load_run_state("u1", &scope, &accept.run_id)
        .await
        .expect("load")
        .expect("state");
    assert_eq!(state.metadata["tenant_product_id"], json!("acme:mall"));
    assert_eq!(
        state.model_call_metadata()["tenant_product_id"],
        json!("acme:mall")
    );
}
