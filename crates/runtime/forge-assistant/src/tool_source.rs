//! ToolSource contract for assistant composition.

use forge_agent::ToolDefinition;
use forge_kernel::core::ModuleContext;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::future::Future;
use std::pin::Pin;

use crate::profile::AssistantProfile;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug, Clone)]
pub struct ToolResult {
    pub value: Value,
}

#[derive(Debug, thiserror::Error)]
pub enum ToolSourceError {
    #[error("denied: {0}")]
    Denied(String),
    #[error("invalid: {0}")]
    Invalid(String),
    #[error("unavailable: {0}")]
    Unavailable(String),
    #[error("internal: {0}")]
    Internal(String),
}

pub trait ToolSource: Send + Sync {
    /// Profile `[assistant.*.sources]` key (e.g. `capabilities`, `docs`, `mcp`).
    fn source_key(&self) -> &'static str {
        ""
    }

    fn tools(&self, profile: &AssistantProfile) -> Vec<ToolDefinition>;
    fn is_mutating(&self, tool_name: &str) -> bool;
    fn invoke<'a>(
        &'a self,
        ctx: ModuleContext,
        call: ToolCall,
    ) -> Pin<Box<dyn Future<Output = Result<ToolResult, ToolSourceError>> + Send + 'a>>;
}
