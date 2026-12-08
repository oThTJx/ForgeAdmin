//! Capability catalog as an assistant tool source.

use std::future::Future;
use std::pin::Pin;

use forge_agent::{
    capability_tools, invoke_capability_tool, AgentPrincipal, CapabilityTool, ProjectionError,
};
use forge_compose::CapabilityCatalog;
use forge_contracts::capability::{CapabilityInvokeContext, EffectClass};
use forge_kernel::core::ModuleContext;

use crate::profile::AssistantProfile;
use crate::tool_source::{ToolCall, ToolResult, ToolSource, ToolSourceError};

pub const PERMISSIONS_ATTR: &str = "assistant.permissions";
/// Session audience injected by the host chat path (`operator` | `customer`).
pub const AUDIENCE_ATTR: &str = "assistant.audience";

pub struct CapabilityToolSource {
    catalog: CapabilityCatalog,
    tools: Vec<CapabilityTool>,
}

impl CapabilityToolSource {
    pub fn new(catalog: &CapabilityCatalog) -> Result<Self, ProjectionError> {
        Ok(Self {
            catalog: catalog.clone(),
            tools: capability_tools(catalog)?,
        })
    }
}

impl ToolSource for CapabilityToolSource {
    fn source_key(&self) -> &'static str {
        "capabilities"
    }

    fn tools(&self, _profile: &AssistantProfile) -> Vec<forge_agent::ToolDefinition> {
        self.tools
            .iter()
            .map(|tool| tool.definition.clone())
            .collect()
    }

    fn is_mutating(&self, tool_name: &str) -> bool {
        self.tools
            .iter()
            .find(|tool| tool.capability_id == tool_name)
            .is_some_and(|tool| tool.effect != EffectClass::ReadOnly)
    }

    fn invoke<'a>(
        &'a self,
        ctx: ModuleContext,
        call: ToolCall,
    ) -> Pin<Box<dyn Future<Output = Result<ToolResult, ToolSourceError>> + Send + 'a>> {
        Box::pin(async move {
            let tool = self
                .tools
                .iter()
                .find(|tool| tool.capability_id == call.name)
                .ok_or_else(|| ToolSourceError::Invalid(format!("unknown tool: {}", call.name)))?;
            let permissions: Vec<String> = ctx
                .identity
                .attrs
                .get(PERMISSIONS_ATTR)
                .and_then(|raw| serde_json::from_str(raw).ok())
                .unwrap_or_default();
            let principal = AgentPrincipal {
                identity: ctx.identity.clone(),
                permissions,
            };
            let invoke_ctx = CapabilityInvokeContext {
                identity: ctx.identity,
                trace_id: Some(ctx.trace_id),
                idempotency_key: None,
            };
            invoke_capability_tool(&self.catalog, tool, invoke_ctx, call.arguments, &principal)
                .await
                .map(|value| ToolResult { value })
                .map_err(map_projection_error)
        })
    }
}

fn map_projection_error(error: ProjectionError) -> ToolSourceError {
    match error {
        ProjectionError::PolicyUnknown(message) => ToolSourceError::Denied(message),
        ProjectionError::ApprovalRequired(message) => ToolSourceError::Denied(message),
        ProjectionError::IdempotencyRequired(message) => ToolSourceError::Invalid(message),
        ProjectionError::CapabilityMissing(message) => ToolSourceError::Unavailable(message),
        ProjectionError::KindUnsupported(message) => ToolSourceError::Invalid(message),
    }
}
