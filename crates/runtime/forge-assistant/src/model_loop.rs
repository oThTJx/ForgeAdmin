//! Pluggable model step for tests and gateway wiring.

use std::future::Future;
use std::pin::Pin;

use serde_json::Value;

use crate::tool_source::ToolCall;

#[derive(Debug, Clone)]
pub enum ModelStep {
    Message(String),
    ToolCalls(Vec<ToolCall>),
}

pub type ModelLoopFuture<'a> =
    Pin<Box<dyn Future<Output = Result<ModelStep, String>> + Send + 'a>>;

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
