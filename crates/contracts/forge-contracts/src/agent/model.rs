//! Model gateway contracts (provider-agnostic).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt;
use std::future::Future;
use std::pin::Pin;

use super::error::AgentContractResult;
use crate::canonical::canonical_json_sha256;

/// Request sent to a model gateway (no provider handles).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelRequest {
    pub run_id: String,
    pub turn: u32,
    pub system: Option<String>,
    pub messages: Vec<AgentMessage>,
    pub tools: Vec<ToolSchema>,
    pub metadata: Value,
}

/// Structured model response (tool calls optional).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelResponse {
    pub message: AgentMessage,
    pub tool_calls: Vec<PendingToolCall>,
    pub usage: TokenUsage,
    pub raw: Option<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentRole {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolOrigin {
    Capability {
        id: String,
        version: semver::Version,
    },
    BuiltIn {
        name: String,
    },
    ExternalMcp {
        namespace: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentApprovalPolicy {
    None,
    ConfirmByActor,
    IndependentReview,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ToolCallKey(pub String);

impl ToolCallKey {
    pub fn new(turn: u32, provider_call_id: impl AsRef<str>) -> Self {
        Self(format!("turn:{turn}:call:{}", provider_call_id.as_ref()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ToolCallKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for ToolCallKey {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolContractFingerprint {
    pub schema_hash: String,
    pub policy_hash: String,
    pub origin: ToolOrigin,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolSchema {
    pub name: String,
    pub description: String,
    pub parameters: Value,
    pub output_schema: Option<Value>,
    pub fingerprint: ToolContractFingerprint,
    pub approval: AgentApprovalPolicy,
}

impl ToolSchema {
    /// Build schema + policy hashes from projection inputs.
    pub fn from_parts(
        name: impl Into<String>,
        description: impl Into<String>,
        parameters: Value,
        output_schema: Option<Value>,
        origin: ToolOrigin,
        approval: AgentApprovalPolicy,
        permission: &str,
        effect: &str,
        idempotency: &str,
    ) -> Self {
        let name = name.into();
        let description = description.into();
        let schema_payload = serde_json::json!({
            "name": name,
            "description": description,
            "parameters": parameters,
            "output_schema": output_schema,
        });
        let policy_payload = serde_json::json!({
            "permission": permission,
            "effect": effect,
            "approval": approval,
            "idempotency": idempotency,
            "origin": origin,
        });
        Self {
            name,
            description,
            parameters,
            output_schema,
            fingerprint: ToolContractFingerprint {
                schema_hash: canonical_json_sha256(&schema_payload),
                policy_hash: canonical_json_sha256(&policy_payload),
                origin,
            },
            approval,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentMessage {
    pub role: AgentRole,
    pub content: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub tool_call_id: Option<String>,
    #[serde(default)]
    pub tool_calls: Vec<PendingToolCall>,
}

impl AgentMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: AgentRole::System,
            content: content.into(),
            name: None,
            tool_call_id: None,
            tool_calls: Vec::new(),
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: AgentRole::User,
            content: content.into(),
            name: None,
            tool_call_id: None,
            tool_calls: Vec::new(),
        }
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: AgentRole::Assistant,
            content: content.into(),
            name: None,
            tool_call_id: None,
            tool_calls: Vec::new(),
        }
    }

    pub fn assistant_with_calls(
        content: impl Into<String>,
        calls: Vec<PendingToolCall>,
    ) -> Self {
        Self {
            role: AgentRole::Assistant,
            content: content.into(),
            name: None,
            tool_call_id: None,
            tool_calls: calls,
        }
    }

    pub fn tool(
        tool_call_id: impl Into<String>,
        name: impl Into<String>,
        content: impl Into<String>,
    ) -> Self {
        Self {
            role: AgentRole::Tool,
            content: content.into(),
            name: Some(name.into()),
            tool_call_id: Some(tool_call_id.into()),
            tool_calls: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingToolCall {
    pub tool_call_key: ToolCallKey,
    pub provider_call_id: String,
    pub name: String,
    pub arguments: Value,
    pub schema_hash: String,
    pub approval: AgentApprovalPolicy,
    pub origin: ToolOrigin,
}

impl PendingToolCall {
    pub fn requires_approval(&self) -> bool {
        !matches!(self.approval, AgentApprovalPolicy::None)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

impl TokenUsage {
    pub fn total(self) -> u64 {
        self.input_tokens.saturating_add(self.output_tokens)
    }

    pub fn saturating_add(self, other: Self) -> Self {
        Self {
            input_tokens: self.input_tokens.saturating_add(other.input_tokens),
            output_tokens: self.output_tokens.saturating_add(other.output_tokens),
        }
    }
}

pub type ModelFuture<'a> =
    Pin<Box<dyn Future<Output = AgentContractResult<ModelResponse>> + Send + 'a>>;

/// Host-implemented model gateway. Provider errors convert at the boundary.
pub trait ModelGateway: Send + Sync {
    fn complete<'a>(&'a self, request: &'a ModelRequest) -> ModelFuture<'a>;
}

/// Streaming turn events for durable agent drivers.
#[derive(Debug, Clone, PartialEq)]
pub enum ModelTurnEvent {
    TextDelta { text: String },
    Completed(ModelResponse),
}
