//! External MCP server as a ToolSource (namespaced; proves source-agnostic engine).

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;

use forge_agent::ToolDefinition;
use forge_kernel::core::ModuleContext;
use serde_json::{json, Value};

use crate::profile::AssistantProfile;
use crate::tool_source::{ToolCall, ToolResult, ToolSource, ToolSourceError};

/// Fixture / configured external MCP tools under a namespace prefix.
pub struct McpToolSource {
    pub namespace: String,
    tools: Vec<(String, String)>,
    /// name -> handler response factory for tests.
    handlers: Mutex<HashMap<String, Value>>,
}

impl McpToolSource {
    pub fn new(namespace: impl Into<String>) -> Self {
        Self {
            namespace: namespace.into(),
            tools: Vec::new(),
            handlers: Mutex::new(HashMap::new()),
        }
    }

    pub fn with_tool(
        mut self,
        local_name: impl Into<String>,
        permission: impl Into<String>,
    ) -> Self {
        self.tools.push((local_name.into(), permission.into()));
        self
    }

    pub fn set_response(&self, local_name: &str, value: Value) {
        self.handlers
            .lock()
            .expect("poison")
            .insert(local_name.to_string(), value);
    }

    pub fn qualify(&self, local: &str) -> String {
        format!("{}.{}", self.namespace, local)
    }
}

impl ToolSource for McpToolSource {
    fn source_key(&self) -> &'static str {
        "mcp"
    }

    fn tools(&self, _profile: &AssistantProfile) -> Vec<ToolDefinition> {
        self.tools
            .iter()
            .map(|(name, perm)| ToolDefinition::new(self.qualify(name), perm.clone()))
            .collect()
    }

    fn is_mutating(&self, _tool_name: &str) -> bool {
        false
    }

    fn invoke<'a>(
        &'a self,
        _ctx: ModuleContext,
        call: ToolCall,
    ) -> Pin<Box<dyn Future<Output = Result<ToolResult, ToolSourceError>> + Send + 'a>> {
        Box::pin(async move {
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
