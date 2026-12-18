//! Plan D Task D1: AssistantTelemetry recording + panic isolation.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use forge_agent::{
    AgentApprovalPolicy, AgentMessage, IdempotencySupport, MemoryModelAttemptStore, ModelFuture,
    ModelGateway, ModelRequest, ModelResponse, ModelTurnEvent, ModelTurnStream, PendingToolCall,
    StreamingModelGateway, TokenUsage, ToolCallKey, ToolContext, ToolDefinition, ToolFuture,
    ToolHandler, ToolOrigin, ToolRegistry, ToolSchema,
};
use forge_assistant::{
    AssistantAgentStore, AssistantAuthority, AssistantRunEventKind, AssistantTelemetry,
    AssistantTurnService, Audience, MemoryAssistantAgentStore, MemoryAuditSink, TenantScope,
    TurnInput,
};
use forge_contracts::agent::{AgentRunStatus, ApprovalDecision};
use futures_util::stream::{self, StreamExt};
use serde_json::json;

#[derive(Default)]
struct RecordingTelemetry {
    turn_started: Mutex<Vec<&'static str>>,
    ttft: Mutex<Vec<f64>>,
    events: Mutex<Vec<&'static str>>,
    approval_wait: Mutex<Vec<f64>>,
    recovery: Mutex<Vec<&'static str>>,
    terminal: Mutex<Vec<&'static str>>,
    duplicate_terminal: AtomicU64,
    cost: Mutex<Vec<u64>>,
}

impl AssistantTelemetry for RecordingTelemetry {
    fn turn_started(&self, outcome: &'static str) {
        self.turn_started.lock().unwrap().push(outcome);
    }
    fn ttft(&self, seconds: f64) {
        self.ttft.lock().unwrap().push(seconds);
    }
    fn event_appended(&self, kind: &'static str) {
        self.events.lock().unwrap().push(kind);
    }
    fn approval_wait(&self, seconds: f64) {
        self.approval_wait.lock().unwrap().push(seconds);
    }
    fn recovery(&self, outcome: &'static str) {
        self.recovery.lock().unwrap().push(outcome);
    }
    fn terminal(&self, outcome: &'static str) {
        self.terminal.lock().unwrap().push(outcome);
    }
    fn duplicate_terminal(&self) {
        self.duplicate_terminal.fetch_add(1, Ordering::SeqCst);
    }
    fn cost(&self, micros: u64) {
        self.cost.lock().unwrap().push(micros);
    }
}

struct PanicTelemetry {
    hit: AtomicBool,
}

impl AssistantTelemetry for PanicTelemetry {
    fn turn_started(&self, _outcome: &'static str) {
        self.hit.store(true, Ordering::SeqCst);
        panic!("telemetry boom");
    }
    fn ttft(&self, _seconds: f64) {}
    fn event_appended(&self, _kind: &'static str) {}
    fn approval_wait(&self, _seconds: f64) {}
    fn recovery(&self, _outcome: &'static str) {}
    fn terminal(&self, _outcome: &'static str) {}
    fn duplicate_terminal(&self) {}
    fn cost(&self, _micros: u64) {}
}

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

struct EchoHandler;

impl ToolHandler for EchoHandler {
    fn invoke<'a>(&'a self, ctx: ToolContext<'a>) -> ToolFuture<'a> {
        Box::pin(async move { Ok(json!({ "echo": ctx.input })) })
    }
}

fn authority() -> AssistantAuthority {
    AssistantAuthority {
        actor_user_id: "u1".into(),
        tenant: TenantScope::default_tenant(),
        permission_version: 1,
        permissions: vec!["*".into()],
        allowed_tools: vec!["docs.search".into()],
        profile_id: "operator".into(),
        audience: Audience::Operator,
    }
}

fn input(conv: &str, msg: &str) -> TurnInput {
    TurnInput {
        authority: authority(),
        conversation_id: conv.into(),
        message: msg.into(),
        tenant_product_id: None,
        page_context: None,
        system_prompt: "sys".into(),
        client_turn_id: None,
        append_user: true,
    }
}

fn tool_registry() -> ToolRegistry {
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
    tools.register(def, Arc::new(EchoHandler));
    tools
}

#[tokio::test]
async fn accept_and_first_delta_record_turn_started_and_ttft() {
    let store = Arc::new(MemoryAssistantAgentStore::new());
    let telem = Arc::new(RecordingTelemetry::default());
    let model = Arc::new(ScriptedModel {
        rounds: Mutex::new(vec![ModelResponse {
            message: AgentMessage::assistant("hello there"),
            tool_calls: vec![],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 2,
            },
            raw: None,
        }]),
    });
    let svc = AssistantTurnService::new(
        model,
        tool_registry(),
        store.clone(),
        Arc::new(MemoryAuditSink::new()),
        Arc::new(MemoryModelAttemptStore::new()),
    )
    .with_telemetry(telem.clone());

    let accept = svc.start_turn(input("c-ttft", "hi")).await.unwrap();
    assert_eq!(accept.status, AgentRunStatus::Done);

    let started = telem.turn_started.lock().unwrap().clone();
    assert_eq!(started, vec!["accepted"]);
    let ttft = telem.ttft.lock().unwrap().clone();
    assert_eq!(ttft.len(), 1);
    assert!(ttft[0] >= 0.0);
    assert!(telem
        .events
        .lock()
        .unwrap()
        .iter()
        .any(|k| *k == "text_delta" || *k == "run_finished" || *k == "run_started"));
    assert_eq!(telem.terminal.lock().unwrap().as_slice(), &["done"]);
}

#[tokio::test]
async fn approval_wait_records_once_between_required_and_decided() {
    let store = Arc::new(MemoryAssistantAgentStore::new());
    let telem = Arc::new(RecordingTelemetry::default());
    let schema = ToolSchema::from_parts(
        "docs.search",
        "search",
        json!({"type":"object","properties":{},"additionalProperties":false}),
        None,
        ToolOrigin::BuiltIn {
            name: "docs.search".into(),
        },
        AgentApprovalPolicy::ConfirmByActor,
        "docs.search",
        "Write",
        "LocalKey",
    );
    let def =
        ToolDefinition::from_schema(schema.clone(), "docs.search", IdempotencySupport::LocalKey);
    let mut tools = ToolRegistry::new();
    tools.register(def, Arc::new(EchoHandler));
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
        rounds: Mutex::new(vec![
            ModelResponse {
                message: AgentMessage::assistant_with_calls("need write", vec![call.clone()]),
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
        ]),
    });
    let svc = AssistantTurnService::new(
        model,
        tools,
        store.clone(),
        Arc::new(MemoryAuditSink::new()),
        Arc::new(MemoryModelAttemptStore::new()),
    )
    .with_telemetry(telem.clone());

    let accept = svc.start_turn(input("c-appr", "write")).await.unwrap();
    assert_eq!(accept.status, AgentRunStatus::AwaitingApproval);

    tokio::time::sleep(std::time::Duration::from_millis(15)).await;
    svc.submit_approval(
        authority(),
        &accept.run_id,
        call.tool_call_key.clone(),
        ApprovalDecision::Approved,
        None,
    )
    .await
    .unwrap();
    let _ = svc.resume_run(&accept.run_id, "owner-appr").await.unwrap();

    let waits = telem.approval_wait.lock().unwrap().clone();
    assert_eq!(waits.len(), 1, "approval_wait must record once");
    assert!(waits[0] >= 0.0);
}

#[tokio::test]
async fn duplicate_terminal_is_counted_separately() {
    let store = Arc::new(MemoryAssistantAgentStore::new());
    let telem = Arc::new(RecordingTelemetry::default());
    let model = Arc::new(ScriptedModel {
        rounds: Mutex::new(vec![ModelResponse {
            message: AgentMessage::assistant("ok"),
            tool_calls: vec![],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        }]),
    });
    let svc = AssistantTurnService::new(
        model,
        tool_registry(),
        store.clone() as Arc<dyn AssistantAgentStore>,
        Arc::new(MemoryAuditSink::new()),
        Arc::new(MemoryModelAttemptStore::new()),
    )
    .with_telemetry(telem.clone());

    let accept = svc.start_turn(input("c-dup", "hi")).await.unwrap();
    assert_eq!(accept.status, AgentRunStatus::Done);

    // Replaying terminal commit should count as duplicate, not another terminal.
    let mut thread = store
        .load_thread("u1", "tenant:default", Audience::Operator, "c-dup")
        .await
        .unwrap()
        .unwrap();
    let (_v, state) = store
        .load_run_state("u1", "tenant:default", &accept.run_id)
        .await
        .unwrap()
        .unwrap();
    let again = store
        .commit_terminal(&mut thread, &state, AssistantRunEventKind::RunFinished)
        .await
        .unwrap();
    assert!(!again);
    // Service helper that records duplicate when commit returns false.
    svc.record_terminal_outcome(&accept.run_id, "done", false);

    assert_eq!(telem.terminal.lock().unwrap().as_slice(), &["done"]);
    assert_eq!(telem.duplicate_terminal.load(Ordering::SeqCst), 1);
}

#[test]
fn record_cost_forwards_positive_micros_only() {
    let store = Arc::new(MemoryAssistantAgentStore::new());
    let telem = Arc::new(RecordingTelemetry::default());
    let model = Arc::new(ScriptedModel {
        rounds: Mutex::new(vec![]),
    });
    let svc = AssistantTurnService::new(
        model,
        tool_registry(),
        store,
        Arc::new(MemoryAuditSink::new()),
        Arc::new(MemoryModelAttemptStore::new()),
    )
    .with_telemetry(telem.clone());

    svc.record_cost(0);
    svc.record_cost(12_500);
    assert_eq!(telem.cost.lock().unwrap().as_slice(), &[12_500]);
}

#[tokio::test]
async fn panicking_telemetry_does_not_fail_the_turn() {
    let store = Arc::new(MemoryAssistantAgentStore::new());
    let telem = Arc::new(PanicTelemetry {
        hit: AtomicBool::new(false),
    });
    let model = Arc::new(ScriptedModel {
        rounds: Mutex::new(vec![ModelResponse {
            message: AgentMessage::assistant("still ok"),
            tool_calls: vec![],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        }]),
    });
    let svc = AssistantTurnService::new(
        model,
        tool_registry(),
        store,
        Arc::new(MemoryAuditSink::new()),
        Arc::new(MemoryModelAttemptStore::new()),
    )
    .with_telemetry(telem.clone());

    let accept = svc.start_turn(input("c-panic", "hi")).await.unwrap();
    assert_eq!(accept.status, AgentRunStatus::Done);
    assert!(telem.hit.load(Ordering::SeqCst));
}
