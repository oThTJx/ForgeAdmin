//! AgentDriver conformance (replaces Rig adapter suite).

use crate::ConformanceReport;
use forge_agent::{
    AgentApprovalPolicy, AgentDriver, AgentMessage, AgentPrincipal, AgentRunState, AgentRunStatus,
    AgentRunStore, ApprovalExecutor, DriverLimits, DriverOutcome, FencingToken, IdempotencySupport,
    MemoryAgentRunStore, MemoryEventSink, MemoryModelAttemptStore, ModelFuture, ModelGateway,
    ModelRequest, ModelResponse, ModelTurnEvent, ModelTurnStream, NeverCancel, PendingToolCall,
    StreamingModelGateway, TokenUsage, ToolCallKey, ToolContext, ToolDefinition, ToolFuture,
    ToolHandler, ToolOrigin, ToolRegistry, ToolSchema,
};
use forge_kernel::core::Cancellation;
use futures_util::stream;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

struct ScriptedModel {
    rounds: Mutex<Vec<ModelResponse>>,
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
    fn invoke<'a>(&'a self, _ctx: ToolContext<'a>) -> ToolFuture<'a> {
        let hits = Arc::clone(&self.hits);
        Box::pin(async move {
            hits.fetch_add(1, Ordering::SeqCst);
            Ok(json!("ok"))
        })
    }
}

fn schema(name: &str, approval: AgentApprovalPolicy) -> ToolSchema {
    ToolSchema::from_parts(
        name,
        name,
        json!({"type":"object","properties":{},"additionalProperties":false}),
        None,
        ToolOrigin::BuiltIn {
            name: name.to_string(),
        },
        approval,
        name,
        if matches!(approval, AgentApprovalPolicy::None) {
            "ReadOnly"
        } else {
            "Mutating"
        },
        "LocalKey",
    )
}

/// Persistence, approval, and tool-identity checks against AgentDriver.
pub async fn run_agent_conformance(adapter_name: &str) -> ConformanceReport {
    let mut report = ConformanceReport::new("agent", adapter_name);

    let hits = Arc::new(AtomicUsize::new(0));
    let s = schema("echo", AgentApprovalPolicy::ConfirmByActor);
    let call = PendingToolCall {
        tool_call_key: ToolCallKey::new(1, "c1"),
        provider_call_id: "c1".into(),
        name: "echo".into(),
        arguments: json!({}),
        schema_hash: s.fingerprint.schema_hash.clone(),
        approval: s.approval,
        origin: s.fingerprint.origin.clone(),
    };
    let model = Arc::new(ScriptedModel {
        rounds: Mutex::new(vec![ModelResponse {
            message: AgentMessage::assistant_with_calls("need approval", vec![call.clone()]),
            tool_calls: vec![call],
            usage: TokenUsage {
                input_tokens: 5,
                output_tokens: 2,
            },
            raw: None,
        }]),
    });
    let mut tools = ToolRegistry::new();
    tools.register(
        ToolDefinition::from_schema(s.clone(), "tools.echo", IdempotencySupport::LocalKey),
        Arc::new(CountingHandler {
            hits: Arc::clone(&hits),
        }),
    );

    let store = MemoryAgentRunStore::new();
    let state = AgentRunState::new("conf-agent", "conv", "hello", vec![s.clone()]);
    let _ = store.save_versioned(&state, None).await.expect("save");

    let driver = AgentDriver {
        model,
        tools,
        approvals: ApprovalExecutor::new(),
        attempts: Arc::new(MemoryModelAttemptStore::new()),
        limits: DriverLimits::default(),
        principal: AgentPrincipal::new("conf-user", ["tools.echo"]),
        guardrails: Default::default(),
    };
    let events = MemoryEventSink::new();
    let outcome = driver
        .drive(
            &store,
            "conf-agent",
            FencingToken::new(1),
            &Cancellation::new(),
            &NeverCancel,
            &events,
        )
        .await;
    let pause_ok = matches!(outcome, Ok(DriverOutcome::WaitingForApproval { .. }));
    report.check("approval_pause", pause_ok, format!("{outcome:?}"));
    report.check(
        "tool_not_executed_before_approval",
        hits.load(Ordering::SeqCst) == 0,
        format!("hits={}", hits.load(Ordering::SeqCst)),
    );

    let (_, paused) = store
        .load_versioned("conf-agent")
        .await
        .expect("load")
        .expect("present");
    report.check(
        "durable_resume",
        paused.status == AgentRunStatus::AwaitingApproval,
        format!("{:?}", paused.status),
    );

    let simple_model = Arc::new(ScriptedModel {
        rounds: Mutex::new(vec![ModelResponse {
            message: AgentMessage::assistant("pong"),
            tool_calls: vec![],
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
            },
            raw: None,
        }]),
    });
    let mut tools2 = ToolRegistry::new();
    let s2 = schema("noop", AgentApprovalPolicy::None);
    tools2.register(
        ToolDefinition::from_schema(s2.clone(), "tools.noop", IdempotencySupport::LocalKey),
        Arc::new(CountingHandler {
            hits: Arc::new(AtomicUsize::new(0)),
        }),
    );
    let store2 = MemoryAgentRunStore::new();
    let state2 = AgentRunState::new("conf-agent-2", "conv-2", "hi", vec![s2]);
    let _ = store2.save_versioned(&state2, None).await.expect("save");
    let driver2 = AgentDriver {
        model: simple_model,
        tools: tools2,
        approvals: ApprovalExecutor::new(),
        attempts: Arc::new(MemoryModelAttemptStore::new()),
        limits: DriverLimits::default(),
        principal: AgentPrincipal::new("conf-user", ["tools.noop"]),
        guardrails: Default::default(),
    };
    let done = driver2
        .drive(
            &store2,
            "conf-agent-2",
            FencingToken::new(1),
            &Cancellation::new(),
            &NeverCancel,
            &MemoryEventSink::new(),
        )
        .await;
    let complete_ok = matches!(done, Ok(DriverOutcome::Finished));
    report.check("read_only_complete", complete_ok, format!("{done:?}"));

    report
}
