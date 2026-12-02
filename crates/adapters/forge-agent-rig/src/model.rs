//! Scriptable / Rig-backed model gateway boundary.
//!
//! Provider client types stay outside serialized run state. The optional `rig`
//! feature will wrap a live Rig completion path behind this same trait object.

use forge_agent::{
    AgentContractError, AgentMessage, ModelFuture, ModelGateway, ModelRequest, ModelResponse,
    PendingToolCall, TokenUsage,
};
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::Mutex;

/// Scripted gateway used by conformance tests and hosts without live Rig.
#[derive(Debug, Default)]
pub struct RigModelGateway {
    scripted: Mutex<VecDeque<ModelResponse>>,
}

impl RigModelGateway {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_response(&self, response: ModelResponse) {
        self.scripted
            .lock()
            .expect("poison")
            .push_back(response);
    }

    pub fn push_text(&self, text: impl Into<String>, usage: TokenUsage) {
        self.push_response(ModelResponse {
            message: AgentMessage::assistant(text),
            tool_calls: Vec::new(),
            usage,
            raw: None,
        });
    }

    pub fn push_tools(
        &self,
        text: impl Into<String>,
        tool_calls: Vec<PendingToolCall>,
        usage: TokenUsage,
    ) {
        self.push_response(ModelResponse {
            message: AgentMessage::assistant(text),
            tool_calls,
            usage,
            raw: None,
        });
    }
}

impl ModelGateway for RigModelGateway {
    fn complete<'a>(&'a self, request: &'a ModelRequest) -> ModelFuture<'a> {
        Box::pin(async move {
            let mut q = self.scripted.lock().map_err(|_| {
                AgentContractError::Message("rig model gateway poisoned".into())
            })?;
            let mut response = q.pop_front().ok_or_else(|| {
                AgentContractError::Message(format!(
                    "rig model gateway exhausted for run {} turn {}",
                    request.run_id, request.turn
                ))
            })?;
            // Keep provider blobs out of durable state; only opaque JSON metadata.
            if let Some(raw) = response.raw.take() {
                response.raw = Some(sanitize_raw(raw));
            }
            Ok(response)
        })
    }
}

fn sanitize_raw(value: Value) -> Value {
    match value {
        Value::Object(mut map) => {
            map.remove("client");
            map.remove("provider");
            map.remove("http");
            Value::Object(map)
        }
        other => other,
    }
}
