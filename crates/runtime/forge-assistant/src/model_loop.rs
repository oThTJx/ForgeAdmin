//! Pluggable model step for tests and gateway wiring.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use forge_module_ai_api::{
    AiGateway, CallContext, ChatItem, ChatRequest, CommonParams, ContentPart, InvocationOutcome,
    MessageRole, ModelInvocation, ModelOutput, ModelRequest, RouteKey, ToolSpec,
};
use serde_json::json;
use serde_json::Value;
use uuid::Uuid;

use crate::tool_source::ToolCall;

/// Operator assistant chat route — product code never names an upstream model.
pub const ROUTE_ASSISTANT_OPERATOR_CHAT: &str = "assistant.operator.chat";

#[derive(Debug, Clone)]
pub enum ModelStep {
    Message(String),
    ToolCalls(Vec<ToolCall>),
}

pub type ModelLoopFuture<'a> = Pin<Box<dyn Future<Output = Result<ModelStep, String>> + Send + 'a>>;

pub trait ModelLoop: Send + Sync {
    fn next<'a>(&'a self, prompt: &'a str, tools: &'a [String]) -> ModelLoopFuture<'a>;
}

/// Deterministic script for engine tests (no live model).
pub struct ScriptedModel {
    steps: std::sync::Mutex<Vec<ModelStep>>,
}

impl ScriptedModel {
    pub fn new(steps: Vec<ModelStep>) -> Self {
        Self {
            steps: std::sync::Mutex::new(steps),
        }
    }
}

impl ModelLoop for ScriptedModel {
    fn next<'a>(&'a self, _prompt: &'a str, _tools: &'a [String]) -> ModelLoopFuture<'a> {
        Box::pin(async move {
            let mut guard = self.steps.lock().expect("poison");
            if guard.is_empty() {
                return Ok(ModelStep::Message("done".into()));
            }
            Ok(guard.remove(0))
        })
    }
}

pub fn tool_call(name: &str, args: Value) -> ToolCall {
    ToolCall {
        name: name.into(),
        arguments: args,
    }
}

/// Host boot model when no live provider key is configured: always replies,
/// never invents tool calls. Replace with a gateway-backed loop for production AI.
pub struct ReplyModel {
    pub text: String,
}

/// RouteKey-backed model loop over the unified [`AiGateway`].
pub struct GatewayModelLoop {
    gateway: Arc<dyn AiGateway>,
    route: RouteKey,
}

impl GatewayModelLoop {
    pub fn new(gateway: Arc<dyn AiGateway>, route: RouteKey) -> Self {
        Self { gateway, route }
    }

    pub fn operator_chat(gateway: Arc<dyn AiGateway>) -> Self {
        Self::new(
            gateway,
            RouteKey::parse(ROUTE_ASSISTANT_OPERATOR_CHAT).expect("assistant.operator.chat"),
        )
    }

    pub fn route(&self) -> &RouteKey {
        &self.route
    }
}

impl ModelLoop for GatewayModelLoop {
    fn next<'a>(&'a self, prompt: &'a str, tools: &'a [String]) -> ModelLoopFuture<'a> {
        Box::pin(async move {
            let tools = tools
                .iter()
                .map(|name| ToolSpec {
                    name: name.clone(),
                    description: name.clone(),
                    parameters: json!({
                        "type": "object",
                        "additionalProperties": true
                    }),
                })
                .collect();
            let request_id = Uuid::new_v4().to_string();
            let ctx = CallContext::new(request_id.clone(), request_id);
            let invocation = ModelInvocation::new(
                self.route.clone(),
                ModelRequest::Chat(ChatRequest {
                    items: vec![ChatItem::Message {
                        role: MessageRole::User,
                        content: vec![ContentPart::Text {
                            text: prompt.to_string(),
                        }],
                    }],
                    prompt: None,
                    tools,
                    params: CommonParams::default(),
                    provider_options: Value::Null,
                }),
            );
            let outcome = self
                .gateway
                .invoke(ctx, invocation)
                .await
                .map_err(|e| e.to_string())?;
            map_outcome(outcome)
        })
    }
}

fn map_outcome(outcome: InvocationOutcome) -> Result<ModelStep, String> {
    match outcome {
        InvocationOutcome::Accepted(_) => {
            Err("assistant chat route returned async media handle".into())
        }
        InvocationOutcome::Completed(response) => match response.output {
            ModelOutput::Chat { items, text } => {
                let tool_calls: Vec<ToolCall> = items
                    .iter()
                    .filter_map(|item| match item {
                        ChatItem::ToolCall {
                            name, arguments, ..
                        } => Some(ToolCall {
                            name: name.clone(),
                            arguments: arguments.clone(),
                        }),
                        _ => None,
                    })
                    .collect();
                if !tool_calls.is_empty() {
                    return Ok(ModelStep::ToolCalls(tool_calls));
                }
                if let Some(text) = text {
                    return Ok(ModelStep::Message(text));
                }
                let message = items
                    .into_iter()
                    .find_map(|item| match item {
                        ChatItem::Message { content, .. } => content.into_iter().find_map(|part| {
                            match part {
                                ContentPart::Text { text } => Some(text),
                                _ => None,
                            }
                        }),
                        _ => None,
                    })
                    .unwrap_or_default();
                Ok(ModelStep::Message(message))
            }
            other => Err(format!("assistant chat expected chat output, got {other:?}")),
        },
    }
}

impl ReplyModel {
    pub fn online() -> Self {
        Self {
            text: "Assistant runtime is online. Configure a model API key under AI Admin to enable live tool use.".into(),
        }
    }
}

impl ModelLoop for ReplyModel {
    fn next<'a>(&'a self, _prompt: &'a str, _tools: &'a [String]) -> ModelLoopFuture<'a> {
        let text = self.text.clone();
        Box::pin(async move { Ok(ModelStep::Message(text)) })
    }
}
