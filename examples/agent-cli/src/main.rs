//! Agent CLI sample (ADR-001 / ADR-009): AgentDriver without Web or Admin.

use forge_agent::{
    AgentDriver, AgentMessage, AgentPrincipal, AgentRunState, AgentRunStore, ApprovalExecutor,
    DriverLimits, DriverOutcome, FencingToken, IdempotencySupport, MemoryAgentRunStore,
    MemoryEventSink, MemoryModelAttemptStore, ModelFuture, ModelGateway, ModelRequest,
    ModelResponse, ModelTurnEvent, ModelTurnStream, NeverCancel, PendingToolCall,
    StreamingModelGateway, TokenUsage, ToolCallKey, ToolContext, ToolDefinition, ToolFuture,
    ToolHandler, ToolOrigin, ToolRegistry, ToolSchema, AGENT_RUN_FORMAT,
};
use forge_kernel::core::Cancellation;
use futures_util::stream;
use serde_json::json;
use std::sync::{Arc, Mutex};

struct EchoTool;

impl ToolHandler for EchoTool {
    fn invoke<'a>(&'a self, ctx: ToolContext<'a>) -> ToolFuture<'a> {
        Box::pin(async move { Ok(ctx.input) })
    }
}

struct GreeterTool;

impl ToolHandler for GreeterTool {
    fn invoke<'a>(&'a self, ctx: ToolContext<'a>) -> ToolFuture<'a> {
        Box::pin(async move {
            let name = ctx
                .input
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("world");
            Ok(json!({ "hello": name }))
        })
    }
}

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

fn schema(name: &str) -> ToolSchema {
    ToolSchema::from_parts(
        name,
        format!("cli {name}"),
        json!({"type":"object","properties":{},"additionalProperties":true}),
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

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let greet = schema("greet");
    let echo = schema("echo");
    let mut tools = ToolRegistry::new();
    tools.register(
        ToolDefinition::from_schema(greet.clone(), "tools.greet", IdempotencySupport::LocalKey),
        Arc::new(GreeterTool),
    );
    tools.register(
        ToolDefinition::from_schema(echo.clone(), "tools.echo", IdempotencySupport::LocalKey),
        Arc::new(EchoTool),
    );

    let greet_call = PendingToolCall {
        tool_call_key: ToolCallKey::new(1, "c1"),
        provider_call_id: "c1".into(),
        name: "greet".into(),
        arguments: json!({ "name": "forge" }),
        schema_hash: greet.fingerprint.schema_hash.clone(),
        approval: greet.approval,
        origin: greet.fingerprint.origin.clone(),
    };
    let echo_call = PendingToolCall {
        tool_call_key: ToolCallKey::new(1, "c2"),
        provider_call_id: "c2".into(),
        name: "echo".into(),
        arguments: json!({ "ping": true }),
        schema_hash: echo.fingerprint.schema_hash.clone(),
        approval: echo.approval,
        origin: echo.fingerprint.origin.clone(),
    };

    let model = Arc::new(ScriptedModel {
        rounds: Mutex::new(vec![
            ModelResponse {
                message: AgentMessage::assistant_with_calls("greet", vec![greet_call.clone()]),
                tool_calls: vec![greet_call],
                usage: TokenUsage {
                    input_tokens: 1,
                    output_tokens: 1,
                },
                raw: None,
            },
            ModelResponse {
                message: AgentMessage::assistant_with_calls("echo", vec![echo_call.clone()]),
                tool_calls: vec![echo_call],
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
        ]),
    });

    let principal =
        AgentPrincipal::new("cli-user", ["tools.echo", "tools.greet"]).with_entry("agent-cli");
    let store = MemoryAgentRunStore::new();
    let state = AgentRunState::new(
        "cli-run",
        "cli-conv",
        "hi",
        vec![greet.clone(), echo.clone()],
    );
    assert_eq!(state.format_version, AGENT_RUN_FORMAT);
    let _ = store.save_versioned(&state, None).await?;

    let driver = AgentDriver {
        model,
        tools,
        approvals: ApprovalExecutor::new(),
        attempts: Arc::new(MemoryModelAttemptStore::new()),
        limits: DriverLimits::default(),
        guardrails: forge_agent::GuardrailSet::default(),
        principal,
    };
    let events = MemoryEventSink::new();
    let outcome = driver
        .drive(
            &store,
            "cli-run",
            FencingToken::new(1),
            &Cancellation::new(),
            &NeverCancel,
            &events,
        )
        .await?;
    assert_eq!(outcome, DriverOutcome::Finished);

    let (_, final_state) = store.load_versioned("cli-run").await?.expect("present");
    println!("run_id={}", final_state.run_id);
    println!("output={:?}", final_state.last_output);
    assert_eq!(final_state.last_output.as_deref(), Some("ok"));

    Ok(())
}
