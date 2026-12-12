//! Async multi-turn agent driver (Task 6).

use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use forge_agent::{
    reduce, AgentDriver, AgentPrincipal, AgentRunState, AgentTransition, AgentTransitionError,
    DriverLimits, DriverOutcome, FencingToken, IdempotencySupport, MemoryAgentRunStore,
    MemoryEventSink, MemoryModelAttemptStore, ModelFuture, ModelGateway, ModelRequest,
    ModelResponse, ModelTurnEvent, ModelTurnStream, NeverCancel, PendingToolCall, RunControl,
    StreamingModelGateway, TokenUsage, ToolCallKey, ToolContext, ToolDefinition, ToolFuture,
    ToolHandler, ToolOrigin, ToolRegistry, ToolSchema, AGENT_RUN_FORMAT,
};
use forge_contracts::agent::{
    AgentContractError, AgentContractResult, AgentEffect, AgentRole, AgentRunStatus, AgentRunStore,
};
use forge_kernel::core::Cancellation;
use futures_util::stream;
use serde_json::{json, Value};
use std::time::Duration;

struct ScriptedModel {
    rounds: Mutex<Vec<ModelResponse>>,
    calls: AtomicUsize,
    delay: Option<std::time::Duration>,
}

impl ScriptedModel {
    fn new(rounds: Vec<ModelResponse>) -> Self {
        Self {
            rounds: Mutex::new(rounds),
            calls: AtomicUsize::new(0),
            delay: None,
        }
    }

    fn with_delay(rounds: Vec<ModelResponse>, delay: std::time::Duration) -> Self {
        Self {
            rounds: Mutex::new(rounds),
            calls: AtomicUsize::new(0),
            delay: Some(delay),
        }
    }
}

impl ModelGateway for ScriptedModel {
    fn complete<'a>(&'a self, _request: &'a ModelRequest) -> ModelFuture<'a> {
        Box::pin(async move {
            if let Some(delay) = self.delay {
                tokio::time::sleep(delay).await;
            }
            self.calls.fetch_add(1, Ordering::SeqCst);
            let mut guard = self.rounds.lock().expect("poison");
            if guard.is_empty() {
                return Ok(ModelResponse {
                    message: forge_agent::AgentMessage::assistant("done"),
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

struct FlakyOnceControl {
    calls: AtomicUsize,
}

impl RunControl for FlakyOnceControl {
    fn wait_cancelled<'a>(
        &'a self,
        _: &'a str,
    ) -> Pin<Box<dyn std::future::Future<Output = AgentContractResult<()>> + Send + 'a>> {
        Box::pin(async move {
            if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
                return Err(AgentContractError::Message("transient".into()));
            }
            std::future::pending::<()>().await;
            Ok(())
        })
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
            assert!(ctx.tool_call_key.is_some());
            assert!(ctx
                .idempotency_key
                .is_some_and(|k| k.starts_with("assistant:")));
            Ok(json!({ "tool": name, "echo": ctx.input }))
        })
    }
}

fn tool_schema(name: &str) -> ToolSchema {
    ToolSchema::from_parts(
        name,
        format!("fixture {name}"),
        json!({"type":"object","properties":{},"additionalProperties":false}),
        None,
        ToolOrigin::BuiltIn {
            name: name.to_string(),
        },
        forge_agent::AgentApprovalPolicy::None,
        name,
        "ReadOnly",
        "LocalKey",
    )
}

fn write_tool_schema(name: &str) -> ToolSchema {
    ToolSchema::from_parts(
        name,
        format!("write {name}"),
        json!({"type":"object","properties":{},"additionalProperties":false}),
        None,
        ToolOrigin::BuiltIn {
            name: name.to_string(),
        },
        forge_agent::AgentApprovalPolicy::ConfirmByActor,
        name,
        "Mutating",
        "LocalKey",
    )
}

fn pending(schema: &ToolSchema, turn: u32, provider_id: &str, args: Value) -> PendingToolCall {
    PendingToolCall {
        tool_call_key: ToolCallKey::new(turn, provider_id),
        provider_call_id: provider_id.into(),
        name: schema.name.clone(),
        arguments: args,
        schema_hash: schema.fingerprint.schema_hash.clone(),
        approval: schema.approval,
        origin: schema.fingerprint.origin.clone(),
    }
}

fn response_with_calls(content: &str, calls: Vec<PendingToolCall>) -> ModelResponse {
    ModelResponse {
        message: forge_agent::AgentMessage::assistant_with_calls(content, calls.clone()),
        tool_calls: calls,
        usage: TokenUsage {
            input_tokens: 2,
            output_tokens: 2,
        },
        raw: None,
    }
}

#[tokio::test]
async fn multi_round_driver_preserves_tool_history() {
    let orders = tool_schema("read.orders");
    let customers = tool_schema("read.customers");
    let items = tool_schema("read.order_items");
    let tools_meta = vec![orders.clone(), customers.clone(), items.clone()];

    let hits = Arc::new(AtomicUsize::new(0));
    let mut registry = ToolRegistry::new();
    for name in ["read.orders", "read.customers", "read.order_items"] {
        registry.register(
            ToolDefinition::from_schema(tool_schema(name), name, IdempotencySupport::LocalKey),
            Arc::new(CountingHandler {
                name: name.into(),
                hits: Arc::clone(&hits),
            }),
        );
    }

    let model = Arc::new(ScriptedModel::new(vec![
        response_with_calls(
            "round1",
            vec![
                pending(&orders, 1, "c1", json!({})),
                pending(&customers, 1, "c2", json!({})),
            ],
        ),
        response_with_calls(
            "round2",
            vec![pending(&items, 2, "c3", json!({"from": "read.orders"}))],
        ),
        response_with_calls("final answer", vec![]),
    ]));

    let store = MemoryAgentRunStore::new();
    let state = AgentRunState::new("run-1", "conv-1", "hi", tools_meta);
    assert_eq!(state.format_version, AGENT_RUN_FORMAT);
    // Seed as awaiting model.
    let claim = store.save_versioned(&state, None).await.expect("save");
    assert_eq!(claim.version, 1);

    let attempts = Arc::new(MemoryModelAttemptStore::new());
    let driver = AgentDriver {
        model,
        tools: registry,
        approvals: forge_agent::ApprovalExecutor::new(),
        attempts: attempts.clone(),
        limits: DriverLimits::default(),
        principal: AgentPrincipal::new("u1", ["read.orders", "read.customers", "read.order_items"]),
        guardrails: Default::default(),
    };
    let events = MemoryEventSink::new();
    let cancel = Cancellation::new();
    let outcome = driver
        .drive(
            &store,
            "run-1",
            FencingToken::new(1),
            &cancel,
            &NeverCancel,
            &events,
        )
        .await
        .expect("drive");
    assert_eq!(outcome, DriverOutcome::Finished);
    assert_eq!(hits.load(Ordering::SeqCst), 3);

    let (_, final_state) = store
        .load_versioned("run-1")
        .await
        .expect("load")
        .expect("present");
    let tool_msgs: Vec<_> = final_state
        .messages
        .iter()
        .filter(|m| m.role == AgentRole::Tool)
        .collect();
    assert_eq!(tool_msgs.len(), 3);
    assert_eq!(tool_msgs[0].tool_call_id.as_deref(), Some("c1"));
    assert_eq!(tool_msgs[1].tool_call_id.as_deref(), Some("c2"));
    assert_eq!(tool_msgs[2].tool_call_id.as_deref(), Some("c3"));
    assert_eq!(final_state.last_output.as_deref(), Some("final answer"));

    // The leased driver claimed and finished every outbox effect it committed.
    let effects = store.effects("run-1");
    assert!(!effects.is_empty(), "transitions must enqueue effects");
    assert!(
        effects
            .iter()
            .all(|e| e.status == forge_contracts::agent::EffectStatus::Succeeded),
        "all committed effects must be dispatched and finished: {:?}",
        effects.iter().map(|e| e.status).collect::<Vec<_>>()
    );
}

#[test]
fn invalid_transitions_do_not_mutate_bytes() {
    let state = AgentRunState::new("r", "c", "in", vec![tool_schema("echo")]);
    let before = serde_json::to_vec(&state).unwrap();
    let err = reduce(
        &state,
        AgentTransition::ToolSucceeded {
            tool_call_key: ToolCallKey::new(1, "x"),
            output: json!({}),
        },
    )
    .expect_err("invalid");
    assert!(matches!(err, AgentTransitionError::Invalid(_)));
    let after = serde_json::to_vec(&state).unwrap();
    assert_eq!(before, after);
}

#[test]
fn reducer_effects_are_serializable_without_provider_handles() {
    let state = AgentRunState::new("r", "c", "in", vec![tool_schema("echo")]);
    let req = state.pending_model_call.clone().expect("queued");
    let json = serde_json::to_value(AgentEffect::CallModel(req)).unwrap();
    assert!(json.get("CallModel").is_some() || json.to_string().contains("run_id"));

    let result = reduce(
        &state,
        AgentTransition::Cancel {
            reason: "stop".into(),
        },
    )
    .unwrap();
    assert!(result.effects.is_empty());
    assert_eq!(
        result.next_state.status,
        forge_agent::AgentRunStatus::Cancelled
    );
    let _ = serde_json::to_vec(&result.next_state).unwrap();
}

#[tokio::test]
async fn write_pauses_for_approval_then_executes_once() {
    let write = write_tool_schema("write.note");
    let hits = Arc::new(AtomicUsize::new(0));
    let mut registry = ToolRegistry::new();
    registry.register(
        ToolDefinition::from_schema(write.clone(), "write.note", IdempotencySupport::LocalKey),
        Arc::new(CountingHandler {
            name: "write.note".into(),
            hits: Arc::clone(&hits),
        }),
    );

    let model = Arc::new(ScriptedModel::new(vec![
        response_with_calls("need write", vec![pending(&write, 1, "w1", json!({}))]),
        response_with_calls("done after write", vec![]),
    ]));

    let store = MemoryAgentRunStore::new();
    let state = AgentRunState::new("run-w", "conv-w", "write", vec![write.clone()]);
    store.save_versioned(&state, None).await.unwrap();

    let driver = AgentDriver {
        model: model.clone(),
        tools: registry,
        approvals: forge_agent::ApprovalExecutor::new(),
        attempts: Arc::new(MemoryModelAttemptStore::new()),
        limits: DriverLimits::default(),
        principal: AgentPrincipal::new("u1", ["write.note"]),
        guardrails: Default::default(),
    };
    let events = MemoryEventSink::new();
    let cancel = Cancellation::new();
    let outcome = driver
        .drive(
            &store,
            "run-w",
            FencingToken::new(1),
            &cancel,
            &NeverCancel,
            &events,
        )
        .await
        .unwrap();
    match outcome {
        DriverOutcome::WaitingForApproval { tool_call_keys } => {
            assert_eq!(tool_call_keys.len(), 1);
            assert_eq!(hits.load(Ordering::SeqCst), 0);
            // Approve as a different reviewer.
            let (claim, st) = store.load_versioned("run-w").await.unwrap().unwrap();
            let tr = reduce(
                &st,
                AgentTransition::Approve {
                    tool_call_key: tool_call_keys[0].clone(),
                    reviewer_id: "reviewer-2".into(),
                },
            )
            .unwrap();
            store
                .save_versioned(&tr.next_state, Some(claim.version))
                .await
                .unwrap();
        }
        other => panic!("expected approval pause, got {other:?}"),
    }

    let outcome = driver
        .drive(
            &store,
            "run-w",
            FencingToken::new(1),
            &cancel,
            &NeverCancel,
            &events,
        )
        .await
        .unwrap();
    assert_eq!(outcome, DriverOutcome::Finished);
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn max_tool_calls_fails_closed() {
    let echo = tool_schema("echo");
    let hits = Arc::new(AtomicUsize::new(0));
    let mut registry = ToolRegistry::new();
    registry.register(
        ToolDefinition::from_schema(echo.clone(), "echo", IdempotencySupport::LocalKey),
        Arc::new(CountingHandler {
            name: "echo".into(),
            hits: Arc::clone(&hits),
        }),
    );
    let model = Arc::new(ScriptedModel::new(vec![
        response_with_calls("t1", vec![pending(&echo, 1, "e1", json!({}))]),
        response_with_calls("t2", vec![pending(&echo, 2, "e2", json!({}))]),
        response_with_calls("t3", vec![pending(&echo, 3, "e3", json!({}))]),
        response_with_calls("end", vec![]),
    ]));
    let store = MemoryAgentRunStore::new();
    let state = AgentRunState::new("run-m", "c", "x", vec![echo]);
    store.save_versioned(&state, None).await.unwrap();
    let driver = AgentDriver {
        model,
        tools: registry,
        approvals: forge_agent::ApprovalExecutor::new(),
        attempts: Arc::new(MemoryModelAttemptStore::new()),
        limits: DriverLimits {
            max_model_turns: 16,
            max_tool_calls: 2,
            ..DriverLimits::default()
        },
        principal: AgentPrincipal::new("u1", ["echo"]),
        guardrails: Default::default(),
    };
    let outcome = driver
        .drive(
            &store,
            "run-m",
            FencingToken::new(1),
            &Cancellation::new(),
            &NeverCancel,
            &MemoryEventSink::new(),
        )
        .await
        .unwrap();
    assert_eq!(outcome, DriverOutcome::Cancelled);
    let (_, state) = store.load_versioned("run-m").await.unwrap().unwrap();
    assert_eq!(
        state.status,
        forge_contracts::agent::AgentRunStatus::Cancelled
    );
    assert_eq!(state.failure_message.as_deref(), Some("max_tool_calls"));
    assert!(hits.load(Ordering::SeqCst) <= 2);
    assert_eq!(state.tool_calls_used, 2);
}

struct FailingRunControl;

impl RunControl for FailingRunControl {
    fn wait_cancelled<'a>(
        &'a self,
        _run_id: &'a str,
    ) -> Pin<Box<dyn std::future::Future<Output = AgentContractResult<()>> + Send + 'a>> {
        Box::pin(async { std::future::pending().await })
    }

    fn cancelled_now<'a>(
        &'a self,
        _run_id: &'a str,
    ) -> Pin<Box<dyn std::future::Future<Output = AgentContractResult<bool>> + Send + 'a>> {
        Box::pin(async {
            Err(AgentContractError::Message(
                "durable cancellation lookup failed".into(),
            ))
        })
    }
}

#[tokio::test]
async fn durable_cancel_lookup_error_stops_driver() {
    let store = MemoryAgentRunStore::new();
    let mut state = AgentRunState::new("run-control", "c", "x", vec![]);
    state.status = forge_agent::AgentRunStatus::AwaitingApproval;
    store.save_versioned(&state, None).await.unwrap();
    let driver = AgentDriver {
        model: Arc::new(ScriptedModel::new(vec![])),
        tools: ToolRegistry::new(),
        approvals: forge_agent::ApprovalExecutor::new(),
        attempts: Arc::new(MemoryModelAttemptStore::new()),
        limits: DriverLimits::default(),
        principal: AgentPrincipal::new("u1", std::iter::empty::<&str>()),
        guardrails: Default::default(),
    };

    let err = driver
        .drive(
            &store,
            "run-control",
            FencingToken::new(1),
            &Cancellation::new(),
            &FailingRunControl,
            &MemoryEventSink::new(),
        )
        .await
        .expect_err("cancel lookup failure must stop execution");
    assert!(err
        .to_string()
        .contains("durable cancellation lookup failed"));
}

#[tokio::test]
async fn flaky_control_does_not_cancel() {
    let model = Arc::new(ScriptedModel::with_delay(
        vec![response_with_calls("ok", vec![])],
        std::time::Duration::from_millis(150),
    ));
    let store = MemoryAgentRunStore::new();
    let state = AgentRunState::new("run-flaky", "c", "hi", vec![]);
    store.save_versioned(&state, None).await.unwrap();
    let driver = AgentDriver {
        model: model.clone(),
        tools: ToolRegistry::new(),
        approvals: forge_agent::ApprovalExecutor::new(),
        attempts: Arc::new(MemoryModelAttemptStore::new()),
        limits: DriverLimits::default(),
        principal: AgentPrincipal::new("u1", std::iter::empty::<&str>()),
        guardrails: Default::default(),
    };
    let outcome = driver
        .drive(
            &store,
            "run-flaky",
            FencingToken::new(1),
            &Cancellation::new(),
            &FlakyOnceControl {
                calls: AtomicUsize::new(0),
            },
            &MemoryEventSink::new(),
        )
        .await
        .expect("drive");
    assert_eq!(outcome, DriverOutcome::Finished);
    assert_eq!(model.calls.load(Ordering::SeqCst), 1);
}

struct SleepingHandler {
    delay: Duration,
}

impl ToolHandler for SleepingHandler {
    fn invoke<'a>(&'a self, _ctx: ToolContext<'a>) -> ToolFuture<'a> {
        let delay = self.delay;
        Box::pin(async move {
            tokio::time::sleep(delay).await;
            Ok(json!({ "slept": true }))
        })
    }
}

#[tokio::test]
async fn limits_tool_timeout_yields_tool_unknown() {
    let echo = tool_schema("echo");
    let mut registry = ToolRegistry::new();
    registry.register(
        ToolDefinition::from_schema(echo.clone(), "echo", IdempotencySupport::LocalKey),
        Arc::new(SleepingHandler {
            delay: Duration::from_secs(1),
        }),
    );
    let model = Arc::new(ScriptedModel::new(vec![response_with_calls(
        "t1",
        vec![pending(&echo, 1, "e1", json!({}))],
    )]));
    let store = MemoryAgentRunStore::new();
    let state = AgentRunState::new("run-to", "c", "x", vec![echo]);
    store.save_versioned(&state, None).await.unwrap();
    let driver = AgentDriver {
        model,
        tools: registry,
        approvals: forge_agent::ApprovalExecutor::new(),
        attempts: Arc::new(MemoryModelAttemptStore::new()),
        limits: DriverLimits {
            tool_timeout: Duration::from_millis(50),
            ..DriverLimits::default()
        },
        principal: AgentPrincipal::new("u1", ["echo"]),
        guardrails: Default::default(),
    };
    let outcome = driver
        .drive(
            &store,
            "run-to",
            FencingToken::new(1),
            &Cancellation::new(),
            &NeverCancel,
            &MemoryEventSink::new(),
        )
        .await
        .unwrap();
    assert!(matches!(
        outcome,
        DriverOutcome::OutcomeUnknown { code } if code == "TOOL_TIMEOUT"
    ));
    let (_, state) = store.load_versioned("run-to").await.unwrap().unwrap();
    assert_eq!(state.status, AgentRunStatus::OutcomeUnknown);
}

#[tokio::test]
async fn limits_persisted_tool_calls_used_blocks_execution() {
    let echo = tool_schema("echo");
    let hits = Arc::new(AtomicUsize::new(0));
    let mut registry = ToolRegistry::new();
    registry.register(
        ToolDefinition::from_schema(echo.clone(), "echo", IdempotencySupport::LocalKey),
        Arc::new(CountingHandler {
            name: "echo".into(),
            hits: Arc::clone(&hits),
        }),
    );
    let call = pending(&echo, 1, "e1", json!({}));
    let model = Arc::new(ScriptedModel::new(vec![response_with_calls(
        "t1",
        vec![call.clone()],
    )]));
    let store = MemoryAgentRunStore::new();
    let mut state = AgentRunState::new("run-used", "c", "x", vec![echo]);
    // Simulate a restarted driver that already burned the budget.
    state.tool_calls_used = 32;
    store.save_versioned(&state, None).await.unwrap();
    let driver = AgentDriver {
        model,
        tools: registry,
        approvals: forge_agent::ApprovalExecutor::new(),
        attempts: Arc::new(MemoryModelAttemptStore::new()),
        limits: DriverLimits {
            max_tool_calls: 32,
            ..DriverLimits::default()
        },
        principal: AgentPrincipal::new("u1", ["echo"]),
        guardrails: Default::default(),
    };
    let outcome = driver
        .drive(
            &store,
            "run-used",
            FencingToken::new(1),
            &Cancellation::new(),
            &NeverCancel,
            &MemoryEventSink::new(),
        )
        .await
        .unwrap();
    assert_eq!(outcome, DriverOutcome::Cancelled);
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    let (_, state) = store.load_versioned("run-used").await.unwrap().unwrap();
    assert_eq!(state.status, AgentRunStatus::Cancelled);
    assert_eq!(state.failure_message.as_deref(), Some("max_tool_calls"));
}

#[tokio::test]
async fn limits_run_deadline_cancels_before_model() {
    let model = Arc::new(ScriptedModel::new(vec![response_with_calls(
        "never",
        vec![],
    )]));
    let store = MemoryAgentRunStore::new();
    let mut state = AgentRunState::new("run-dl", "c", "x", vec![]);
    state.run_deadline_unix = Some(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
            .saturating_sub(1),
    );
    store.save_versioned(&state, None).await.unwrap();
    let driver = AgentDriver {
        model: model.clone(),
        tools: ToolRegistry::new(),
        approvals: forge_agent::ApprovalExecutor::new(),
        attempts: Arc::new(MemoryModelAttemptStore::new()),
        limits: DriverLimits::default(),
        principal: AgentPrincipal::new("u1", std::iter::empty::<&str>()),
        guardrails: Default::default(),
    };
    let outcome = driver
        .drive(
            &store,
            "run-dl",
            FencingToken::new(1),
            &Cancellation::new(),
            &NeverCancel,
            &MemoryEventSink::new(),
        )
        .await
        .unwrap();
    assert_eq!(outcome, DriverOutcome::Cancelled);
    assert_eq!(model.calls.load(Ordering::SeqCst), 0);
    let (_, state) = store.load_versioned("run-dl").await.unwrap().unwrap();
    assert_eq!(state.status, AgentRunStatus::Cancelled);
    assert_eq!(state.failure_message.as_deref(), Some("run_timeout"));
}

#[tokio::test]
async fn approve_then_live_schema_change_is_approval_stale() {
    let hits = Arc::new(AtomicUsize::new(0));
    let schema_v1 = ToolSchema::from_parts(
        "transfer",
        "transfer",
        json!({"type":"object","properties":{"amount":{"type":"integer"}},"additionalProperties":false}),
        None,
        ToolOrigin::BuiltIn {
            name: "transfer".into(),
        },
        forge_contracts::agent::AgentApprovalPolicy::ConfirmByActor,
        "tools.transfer",
        "mutating",
        "supported",
    );
    let mut schema_v1 = schema_v1;
    schema_v1.fingerprint.schema_hash = "h1".into();
    let pending = PendingToolCall {
        tool_call_key: ToolCallKey::new(1, "c1"),
        provider_call_id: "c1".into(),
        name: "transfer".into(),
        arguments: json!({"amount": 1}),
        schema_hash: "h1".into(),
        approval: forge_contracts::agent::AgentApprovalPolicy::ConfirmByActor,
        origin: ToolOrigin::BuiltIn {
            name: "transfer".into(),
        },
    };
    let mut state = AgentRunState::new("run-stale", "c", "pay", vec![schema_v1.clone()]);
    state
        .apply_model_response(ModelResponse {
            message: forge_agent::AgentMessage::assistant("tool"),
            tool_calls: vec![pending.clone()],
            usage: TokenUsage::default(),
            raw: None,
        })
        .unwrap();
    let approved = reduce(
        &state,
        AgentTransition::Approve {
            tool_call_key: pending.tool_call_key.clone(),
            reviewer_id: "reviewer".into(),
        },
    )
    .unwrap();

    let mut schema_v2 = schema_v1.clone();
    schema_v2.fingerprint.schema_hash = "h2".into();
    let mut reg = ToolRegistry::new();
    reg.register(
        ToolDefinition::from_schema(schema_v2, "tools.transfer", IdempotencySupport::LocalKey),
        Arc::new(CountingHits { hits: hits.clone() }),
    );

    let store = MemoryAgentRunStore::new();
    store
        .save_versioned(&approved.next_state, None)
        .await
        .unwrap();
    let driver = AgentDriver {
        model: Arc::new(ScriptedModel::new(vec![])),
        tools: reg,
        approvals: forge_agent::ApprovalExecutor::new(),
        attempts: Arc::new(MemoryModelAttemptStore::new()),
        limits: DriverLimits::default(),
        principal: AgentPrincipal::new("alice", ["tools.transfer"]),
        guardrails: Default::default(),
    };
    let _ = driver
        .drive(
            &store,
            "run-stale",
            FencingToken::new(1),
            &Cancellation::new(),
            &NeverCancel,
            &MemoryEventSink::new(),
        )
        .await
        .unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    let (_, final_state) = store.load_versioned("run-stale").await.unwrap().unwrap();
    assert!(final_state.messages.iter().any(|m| {
        m.role == AgentRole::Tool
            && (m.content.contains("APPROVAL_STALE") || m.content.contains("schema"))
    }));
}

struct CountingHits {
    hits: Arc<AtomicUsize>,
}

impl ToolHandler for CountingHits {
    fn invoke<'a>(&'a self, _ctx: ToolContext<'a>) -> ToolFuture<'a> {
        let hits = self.hits.clone();
        Box::pin(async move {
            hits.fetch_add(1, Ordering::SeqCst);
            Ok(Value::String("executed".into()))
        })
    }
}
