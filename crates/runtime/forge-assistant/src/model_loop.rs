//! Pluggable model step for tests and gateway wiring.

use std::future::Future;
use std::pin::Pin;

use forge_model::{CompletionRequest, Message, MessageRole, ModelGateway, Purpose, ToolSpec};
use serde_json::json;
use serde_json::Value;

use crate::tool_source::ToolCall;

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

/// Purpose-routed model loop backed by a HotSwap [`ModelGateway`] (Admin policy reload).
pub struct GatewayModelLoop {
    gateway: std::sync::Arc<forge_kernel::HotSwap<ModelGateway>>,
}

impl GatewayModelLoop {
    pub fn new(gateway: std::sync::Arc<forge_kernel::HotSwap<ModelGateway>>) -> Self {
        Self { gateway }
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
            let gateway = self.gateway.get();
            let completion = gateway
                .complete(
                    Purpose::ToolUse,
                    CompletionRequest {
                        model: String::new(),
                        messages: vec![Message {
                            role: MessageRole::User,
                            content: prompt.to_string(),
                            tool_call_id: None,
                        }],
                        tools,
                        json_schema: None,
                        max_tokens: None,
                    },
                )
                .await
                .map_err(|e| e.to_string())?;
            if completion.completion.tool_calls.is_empty() {
                return Ok(ModelStep::Message(completion.completion.content));
            }
            Ok(ModelStep::ToolCalls(
                completion
                    .completion
                    .tool_calls
                    .into_iter()
                    .map(|call| ToolCall {
                        name: call.name,
                        arguments: call.arguments,
                    })
                    .collect(),
            ))
        })
    }
}

impl ReplyModel {
    pub fn online() -> Self {
        Self {
            text: "Assistant runtime is online. Configure a model API key under [ai] to enable live tool use.".into(),
        }
    }
}

impl ModelLoop for ReplyModel {
    fn next<'a>(&'a self, _prompt: &'a str, _tools: &'a [String]) -> ModelLoopFuture<'a> {
        let text = self.text.clone();
        Box::pin(async move { Ok(ModelStep::Message(text)) })
    }
}
