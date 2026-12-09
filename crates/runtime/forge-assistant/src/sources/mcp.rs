//! External MCP server as a ToolSource (namespaced; proves source-agnostic engine).

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;

use forge_agent::{AgentApprovalPolicy, IdempotencySupport, ToolOrigin};
use forge_contracts::capability::EffectClass;
use serde_json::{json, Value};

use crate::profile::AssistantProfile;
use crate::tool_source::{
    builtin_tool_schema, AssistantAuthority, AssistantTool, ToolCall, ToolExecutionContext,
    ToolResult, ToolSource, ToolSourceError,
};

/// Fixture / configured external MCP tools under a namespace prefix.
pub struct McpToolSource {
    pub namespace: String,
    tools: Vec<(String, String, Value)>,
    /// name -> handler response factory for tests.
    handlers: Mutex<HashMap<String, Value>>,
    /// Simulate transport failure classification in tests.
    fail_mode: Mutex<Option<McpFailMode>>,
}

#[derive(Debug, Clone, Copy)]
pub enum McpFailMode {
    Timeout,
    Disconnect,
    SchemaChanged,
}

impl McpToolSource {
    pub fn new(namespace: impl Into<String>) -> Self {
        Self {
            namespace: namespace.into(),
            tools: Vec::new(),
            handlers: Mutex::new(HashMap::new()),
            fail_mode: Mutex::new(None),
        }
    }

    pub fn with_tool(
        mut self,
        local_name: impl Into<String>,
        permission: impl Into<String>,
    ) -> Self {
        let local = local_name.into();
        self.tools.push((
            local,
            permission.into(),
            json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        ));
        self
    }

    pub fn with_tool_schema(
        mut self,
        local_name: impl Into<String>,
        permission: impl Into<String>,
        parameters: Value,
    ) -> Self {
        self.tools
            .push((local_name.into(), permission.into(), parameters));
        self
    }

    pub fn set_response(&self, local_name: &str, value: Value) {
        self.handlers
            .lock()
            .expect("poison")
            .insert(local_name.to_string(), value);
    }

    pub fn set_fail_mode(&self, mode: Option<McpFailMode>) {
        *self.fail_mode.lock().expect("poison") = mode;
    }

    pub fn qualify(&self, local: &str) -> String {
        format!("{}.{}", self.namespace, local)
    }
}

impl ToolSource for McpToolSource {
    fn source_key(&self) -> &'static str {
        "mcp"
    }

    fn project(
        &self,
        _profile: &AssistantProfile,
        _authority: &AssistantAuthority,
    ) -> Result<Vec<AssistantTool>, ToolSourceError> {
        let mut out = Vec::new();
        for (local, perm, parameters) in &self.tools {
            let name = self.qualify(local);
            let schema = builtin_tool_schema(
                &name,
                &format!("MCP tool {name}"),
                parameters.clone(),
                perm,
                EffectClass::External,
                AgentApprovalPolicy::ConfirmByActor,
                IdempotencySupport::Unknown,
                ToolOrigin::ExternalMcp {
                    namespace: self.namespace.clone(),
                },
            );
            out.push(AssistantTool {
                schema,
                source_key: self.source_key().to_string(),
                permission: perm.clone(),
                effect: EffectClass::External,
                idempotency: IdempotencySupport::Unknown,
            });
        }
        Ok(out)
    }

    fn invoke<'a>(
        &'a self,
        _ctx: ToolExecutionContext,
        call: ToolCall,
    ) -> Pin<Box<dyn Future<Output = Result<ToolResult, ToolSourceError>> + Send + 'a>> {
        Box::pin(async move {
            if let Some(mode) = *self.fail_mode.lock().expect("poison") {
                let msg = match mode {
                    McpFailMode::Timeout => "mcp timeout",
                    McpFailMode::Disconnect => "mcp disconnect",
                    McpFailMode::SchemaChanged => "mcp schema changed",
                };
                // Unknown idempotency stays non-retryable after transport error.
                return Err(ToolSourceError::RemoteUncertain(msg.into()));
            }
            let prefix = format!("{}.", self.namespace);
            let local = call.name.strip_prefix(&prefix).ok_or_else(|| {
                ToolSourceError::Invalid(format!("not namespaced: {}", call.name))
            })?;
            let value = self
                .handlers
                .lock()
                .expect("poison")
                .get(local)
                .cloned()
                .unwrap_or_else(|| json!({"ok": true, "tool": local}));
            Ok(ToolResult { value })
        })
    }
}
