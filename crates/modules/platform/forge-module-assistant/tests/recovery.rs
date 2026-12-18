//! Plan D Task D4: recovery resumes after owner drop (drill executable form).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use forge_agent::{
    AgentApprovalPolicy, AgentMessage, IdempotencySupport, MemoryModelAttemptStore, ModelFuture,
    ModelGateway, ModelRequest, ModelResponse, ModelTurnEvent, ModelTurnStream, PendingToolCall,
    StreamingModelGateway, TokenUsage, ToolCallKey, ToolContext, ToolDefinition, ToolFuture,
    ToolHandler, ToolOrigin, ToolRegistry, ToolSchema,
};
use forge_assistant::{
    AssistantAgentStore, AssistantAuthority, AssistantRunEventKind, AssistantTurnService, Audience,
    MemoryAssistantAgentStore, MemoryAuditSink, ModelAttemptStore, TenantScope, TurnInput,
};
use forge_contracts::agent::{AgentRunStatus, ApprovalDecision};
use forge_module_assistant::recover_assistant_tick;
use futures_util::stream::{self, StreamExt};
use serde_json::json;

struct ScriptedModel {
    rounds: Mutex<Vec<ModelResponse>>,
}

impl ModelGateway for ScriptedModel {
    fn complete<'a>(&'a self, _request: &'a ModelRequest) -> ModelFuture<'a> {
        Box::pin(async move {
            let mut guard = self.rounds.lock().unwrap();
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
        Box::pin(
            stream::once(async move { ModelGateway::complete(self, request).await }).flat_map(
                |res| match res {
                    Ok(response) => {
                        let text = response.message.content.clone();
                        stream::iter(vec![
                            Ok(ModelTurnEvent::TextDelta { text }),
                            Ok(ModelTurnEvent::Completed(response)),
                        ])
                    }
                    Err(err) => stream::iter(vec![Err(err)]),
                },
            ),
        )
    }
}

struct CountingHandler {
    hits: Arc<AtomicUsize>,
}

impl ToolHandler for CountingHandler {
    fn invoke<'a>(&'a self, _ctx: ToolContext<'a>) -> ToolFuture<'a> {
        Box::pin(async move {
            self.hits.fetch_add(1, Ordering::SeqCst);
            Ok(json!({ "ok": true }))
        })
    }
}

fn authority() -> AssistantAuthority {
    AssistantAuthority {
        actor_user_id: "u1".into(),
        tenant: TenantScope::default_tenant(),
        permission_version: 1,
        permissions: vec!["*".into()],
        allowed_tools: vec!["orders.refund".into()],
        profile_id: "operator".into(),
        audience: Audience::Operator,
    }
}

fn input(msg: &str) -> TurnInput {
    TurnInput {
        authority: authority(),
        conversation_id: "c-recovery".into(),
        message: msg.into(),
        tenant_product_id: None,
        page_context: None,
        system_prompt: "sys".into(),
        client_turn_id: None,
        append_user: true,
    }
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Drop the owning turn service, build a new one on the same store, recover + resume.
#[tokio::test]
async fn recovery_resumes_after_owner_drop() {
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
        "Write",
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
            hits: Arc::clone(&hits),
        }),
    );
    let call = PendingToolCall {
        tool_call_key: ToolCallKey::new(1, "refund-1"),
        provider_call_id: "refund-1".into(),
        name: schema.name.clone(),
        arguments: json!({}),
        schema_hash: schema.fingerprint.schema_hash.clone(),
        approval: schema.approval,
        origin: schema.fingerprint.origin.clone(),
    };
    let model = Arc::new(ScriptedModel {
        rounds: Mutex::new(vec![
            ModelResponse {
                message: AgentMessage::assistant_with_calls("need approval", vec![call.clone()]),
                tool_calls: vec![call.clone()],
                usage: TokenUsage {
                    input_tokens: 1,
                    output_tokens: 1,
                },
                raw: None,
            },
            ModelResponse {
                message: AgentMessage::assistant("finished after recovery"),
                tool_calls: vec![],
                usage: TokenUsage {
                    input_tokens: 1,
                    output_tokens: 1,
                },
                raw: None,
            },
        ]),
    });
    let store: Arc<dyn AssistantAgentStore> = Arc::new(MemoryAssistantAgentStore::new());
    let attempts: Arc<dyn ModelAttemptStore> = Arc::new(MemoryModelAttemptStore::new());

    let svc1 = AssistantTurnService::new(
        Arc::clone(&model) as Arc<dyn StreamingModelGateway>,
        tools.clone(),
        Arc::clone(&store),
        Arc::new(MemoryAuditSink::new()),
        Arc::clone(&attempts),
    );
    let accept = svc1.start_turn(input("refund")).await.expect("start");
    assert_eq!(accept.status, AgentRunStatus::AwaitingApproval);
    svc1.submit_approval(
        authority(),
        &accept.run_id,
        call.tool_call_key.clone(),
        ApprovalDecision::Approved,
        None,
    )
    .await
    .expect("approve");
    // Owner disappears before resume (process death).
    drop(svc1);

    let svc2 = AssistantTurnService::new(
        model as Arc<dyn StreamingModelGateway>,
        tools,
        Arc::clone(&store),
        Arc::new(MemoryAuditSink::new()),
        attempts,
    );
    let report = recover_assistant_tick(store.as_ref(), now_unix(), 0)
        .await
        .expect("recover tick");
    assert!(
        report.resumable.contains(&accept.run_id),
        "orphaned approved run must be resumable: {:?}",
        report.resumable
    );

    let outcome = svc2
        .resume_run(
            &accept.run_id,
            &format!("recovery:{}:{}", std::process::id(), accept.run_id),
        )
        .await
        .expect("resume after owner drop");
    assert!(matches!(outcome, forge_agent::DriverOutcome::Finished));
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    let events = store
        .events_after("u1", "tenant:default", &accept.run_id, 0, 200)
        .await
        .expect("events");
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
        "exactly one terminal event after recovery: {events:?}"
    );
    assert!(matches!(
        terminals[0].kind,
        AssistantRunEventKind::RunFinished
    ));

    let messages = store
        .load_messages("u1", "tenant:default", "c-recovery", 0, 100)
        .await
        .expect("messages");
    let assistant_msgs: Vec<_> = messages
        .iter()
        .filter(|m| m.role == forge_contracts::agent::AgentRole::Assistant)
        .collect();
    assert!(
        !assistant_msgs.is_empty(),
        "assistant message must exist after recovery"
    );
}

#[tokio::test]
async fn recovery_pg_owner_drop_skips_without_database_url() {
    if std::env::var_os("FORGE_DATABASE_URL").is_none() {
        // Explicit skip path for environments without PG (CI dry gates).
        return;
    }
    // Full PG drill is exercised by scripts/assistant-recovery-drill.* when
    // FORGE_DATABASE_URL is set; memory path above is the always-on proof.
}
