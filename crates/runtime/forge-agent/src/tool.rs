use crate::error::{AgentError, AgentResult};
use forge_kernel::core::{AuthorizationDecision, Cancellation, Identity};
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

#[derive(Debug, Clone)]
pub struct ToolDefinition {
    pub name: String,
    pub permission: String,
    /// When false, Runner must not auto-retry a failed invocation.
    pub idempotent: bool,
}

impl ToolDefinition {
    pub fn new(name: impl Into<String>, permission: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            permission: permission.into(),
            idempotent: false,
        }
    }

    pub fn idempotent(mut self, yes: bool) -> Self {
        self.idempotent = yes;
        self
    }
}

pub struct ToolContext<'a> {
    pub principal: &'a AgentPrincipal,
    pub cancel: &'a Cancellation,
    pub input: Value,
}

pub type ToolFuture<'a> = Pin<Box<dyn Future<Output = AgentResult<Value>> + Send + 'a>>;

pub trait ToolHandler: Send + Sync {
    fn invoke<'a>(&'a self, ctx: ToolContext<'a>) -> ToolFuture<'a>;
}

pub struct RegisteredTool {
    pub def: ToolDefinition,
    pub handler: Arc<dyn ToolHandler>,
}

#[derive(Default)]
pub struct ToolRegistry {
    tools: HashMap<String, RegisteredTool>,
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, def: ToolDefinition, handler: Arc<dyn ToolHandler>) {
        self.tools
            .insert(def.name.clone(), RegisteredTool { def, handler });
    }

    pub fn get(&self, name: &str) -> Option<&RegisteredTool> {
        self.tools.get(name)
    }

    pub fn can_invoke(&self, principal: &AgentPrincipal, tool_name: &str) -> AuthorizationDecision {
        let Some(tool) = self.tools.get(tool_name) else {
            return AuthorizationDecision::Deny {
                reason_code: "tool_unknown",
            };
        };
        if principal.has_permission(&tool.def.permission) {
            AuthorizationDecision::Allow
        } else {
            AuthorizationDecision::Deny {
                reason_code: "tool_permission_denied",
            }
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
        match self.can_invoke(principal, tool_name) {
            AuthorizationDecision::Allow => {}
            AuthorizationDecision::Deny { reason_code } => {
                return Err(AgentError::ToolDenied(reason_code));
            }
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
            })
            .await?;
        Ok((def, output))
    }
}
