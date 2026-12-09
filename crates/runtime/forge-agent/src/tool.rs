use crate::error::{AgentError, AgentResult};
use forge_contracts::agent::ToolSchema;
use forge_kernel::core::{AuthorizationDecision, Cancellation, Identity};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

/// Who may invoke tools (permission codes; ADR-002 Action dimension).
#[derive(Debug, Clone)]
pub struct AgentPrincipal {
    pub identity: Identity,
    pub permissions: Vec<String>,
}

impl AgentPrincipal {
    pub fn new(
        user_id: impl Into<String>,
        permissions: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            identity: Identity {
                user_id: Some(user_id.into()),
                entry: None,
                attrs: forge_kernel::core::AttrMap::new(),
                perm_version: 0,
            },
            permissions: permissions.into_iter().map(Into::into).collect(),
        }
    }

    /// Align with Admin multi-entry (`Identity.entry`, ADR-010 / ADR-029).
    pub fn with_entry(mut self, entry: impl Into<String>) -> Self {
        self.identity.entry = Some(forge_kernel::core::EntryId(entry.into()));
        self
    }

    pub fn has_permission(&self, code: &str) -> bool {
        forge_kernel::core::permissions_grant(self.permissions.iter().map(String::as_str), code)
    }
}

/// How a projected tool supports idempotent replay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IdempotencySupport {
    Unsupported,
    LocalKey,
    RemoteKey,
    NaturalKey,
    /// Remote/MCP uncertainty — never promoted to retryable after transport error.
    Unknown,
}

impl IdempotencySupport {
    pub fn is_retryable(self) -> bool {
        matches!(
            self,
            Self::LocalKey | Self::RemoteKey | Self::NaturalKey
        )
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unsupported => "Unsupported",
            Self::LocalKey => "LocalKey",
            Self::RemoteKey => "RemoteKey",
            Self::NaturalKey => "NaturalKey",
            Self::Unknown => "Unknown",
        }
    }
}

/// Registered tool definition — always carries a fingerprinted schema.
#[derive(Debug, Clone)]
pub struct ToolDefinition {
    pub schema: ToolSchema,
    pub permission: String,
    pub idempotency: IdempotencySupport,
}

impl ToolDefinition {
    pub fn name(&self) -> &str {
        &self.schema.name
    }

    pub fn is_idempotent(&self) -> bool {
        self.idempotency.is_retryable()
    }

    /// Build from an already-validated schema + policy fields.
    pub fn from_schema(
        schema: ToolSchema,
        permission: impl Into<String>,
        idempotency: IdempotencySupport,
    ) -> Self {
        Self {
            schema,
            permission: permission.into(),
            idempotency,
        }
    }

}

pub struct ToolContext<'a> {
    pub principal: &'a AgentPrincipal,
    pub cancel: &'a Cancellation,
    pub input: Value,
    pub tool_call_key: Option<&'a str>,
    pub idempotency_key: Option<&'a str>,
}

pub type ToolFuture<'a> = Pin<Box<dyn Future<Output = AgentResult<Value>> + Send + 'a>>;

pub trait ToolHandler: Send + Sync {
    fn invoke<'a>(&'a self, ctx: ToolContext<'a>) -> ToolFuture<'a>;
}

#[derive(Clone)]
pub struct RegisteredTool {
    pub def: ToolDefinition,
    pub handler: Arc<dyn ToolHandler>,
}

#[derive(Clone, Default)]
pub struct ToolRegistry {
    tools: HashMap<String, RegisteredTool>,
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, def: ToolDefinition, handler: Arc<dyn ToolHandler>) {
        self.tools
            .insert(def.name().to_string(), RegisteredTool { def, handler });
    }

    pub fn get(&self, name: &str) -> Option<&RegisteredTool> {
        self.tools.get(name)
    }

    pub fn schemas(&self) -> Vec<ToolSchema> {
        self.tools
            .values()
            .map(|t| t.def.schema.clone())
            .collect()
    }

    pub fn can_invoke(&self, principal: &AgentPrincipal, tool_name: &str) -> AuthorizationDecision {
        let Some(tool) = self.tools.get(tool_name) else {
            return AuthorizationDecision::deny("tool_unknown");
        };
        if principal.has_permission(&tool.def.permission) {
            AuthorizationDecision::allow()
        } else {
            AuthorizationDecision::deny("tool_permission_denied")
        }
    }

    pub async fn invoke(
        &self,
        principal: &AgentPrincipal,
        cancel: &Cancellation,
        tool_name: &str,
        input: Value,
    ) -> AgentResult<(ToolDefinition, Value)> {
        if cancel.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        let decision = self.can_invoke(principal, tool_name);
        if !decision.allowed() {
            return Err(AgentError::ToolDenied(decision.reason_code));
        }
        let tool = self
            .tools
            .get(tool_name)
            .ok_or_else(|| AgentError::UnknownTool(tool_name.to_string()))?;
        let def = tool.def.clone();
        let output = tool
            .handler
            .invoke(ToolContext {
                principal,
                cancel,
                input,
                tool_call_key: None,
                idempotency_key: None,
            })
            .await?;
        Ok((def, output))
    }

    pub async fn invoke_keyed(
        &self,
        principal: &AgentPrincipal,
        cancel: &Cancellation,
        tool_name: &str,
        input: Value,
        tool_call_key: &str,
        idempotency_key: &str,
    ) -> AgentResult<(ToolDefinition, Value)> {
        if cancel.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        let decision = self.can_invoke(principal, tool_name);
        if !decision.allowed() {
            return Err(AgentError::ToolDenied(decision.reason_code));
        }
        let tool = self
            .tools
            .get(tool_name)
            .ok_or_else(|| AgentError::UnknownTool(tool_name.to_string()))?;
        let def = tool.def.clone();
        let output = tool
            .handler
            .invoke(ToolContext {
                principal,
                cancel,
                input,
                tool_call_key: Some(tool_call_key),
                idempotency_key: Some(idempotency_key),
            })
            .await?;
        Ok((def, output))
    }
}
