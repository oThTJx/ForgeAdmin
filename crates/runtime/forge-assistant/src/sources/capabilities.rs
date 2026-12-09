//! Capability catalog as an assistant tool source.

use std::future::Future;
use std::pin::Pin;

use forge_agent::{invoke_capability_tool, AgentPrincipal, CapabilityToolSet, ProjectionError};
use forge_compose::CapabilityCatalog;
use forge_contracts::capability::CapabilityInvokeContext;

use crate::profile::AssistantProfile;
use crate::tool_source::{
    AssistantAuthority, AssistantTool, ToolCall, ToolExecutionContext, ToolResult, ToolSource,
    ToolSourceError,
};

pub const PERMISSIONS_ATTR: &str = "assistant.permissions";
/// Session audience injected by the host chat path (`operator` | `customer`).
pub const AUDIENCE_ATTR: &str = "assistant.audience";

pub struct CapabilityToolSource {
    catalog: CapabilityCatalog,
}

impl CapabilityToolSource {
    pub fn new(catalog: &CapabilityCatalog) -> Result<Self, ProjectionError> {
        // Defer strict projection to `project` / `invoke` with an allowlist so
        // unrelated catalog entries without schemas do not block startup.
        Ok(Self {
            catalog: catalog.clone(),
        })
    }

    pub fn with_allowlist(
        catalog: &CapabilityCatalog,
        allowed: &[String],
    ) -> Result<Self, ProjectionError> {
        // Eager preflight for an explicit allowlist.
        let _ = CapabilityToolSet::from_catalog(catalog, allowed)?;
        Ok(Self {
            catalog: catalog.clone(),
        })
    }

    fn set_for(&self, allowed: &[String]) -> Result<CapabilityToolSet, ToolSourceError> {
        CapabilityToolSet::from_catalog(&self.catalog, allowed).map_err(map_projection_error)
    }
}

impl ToolSource for CapabilityToolSource {
    fn source_key(&self) -> &'static str {
        "capabilities"
    }

    fn project(
        &self,
        _profile: &AssistantProfile,
        authority: &AssistantAuthority,
    ) -> Result<Vec<AssistantTool>, ToolSourceError> {
        let set = self.set_for(&authority.allowed_tools)?;
        let mut out = Vec::new();
        for tool in set.iter() {
            out.push(AssistantTool {
                schema: tool.definition.schema.clone(),
                source_key: self.source_key().to_string(),
                permission: tool.definition.permission.clone(),
                effect: tool.effect,
                idempotency: tool.definition.idempotency,
            });
        }
        Ok(out)
    }

    fn invoke<'a>(
        &'a self,
        ctx: ToolExecutionContext,
        call: ToolCall,
    ) -> Pin<Box<dyn Future<Output = Result<ToolResult, ToolSourceError>> + Send + 'a>> {
        Box::pin(async move {
            let set = self.set_for(&[call.name.clone()])?;
            let tool = set
                .get(&call.name)
                .ok_or_else(|| ToolSourceError::Invalid(format!("unknown tool: {}", call.name)))?
                .clone();
            let permissions = ctx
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
                tenant: ctx.tenant.clone(),
                trace_id: Some(ctx.trace_id),
                idempotency_key: if ctx.idempotency_key.is_empty() {
                    None
                } else {
                    Some(ctx.idempotency_key.clone())
                },
                run_id: Some(ctx.run_id.clone()),
                tool_call_key: Some(ctx.tool_call_key.as_str().to_string()),
            };
            let arguments = crate::authority::strip_forged_tenant_args(call.arguments);
            let value = invoke_capability_tool(
                &self.catalog,
                &tool,
                invoke_ctx,
                arguments,
                &principal,
            )
            .await
            .map_err(map_projection_error)?;
            Ok(ToolResult { value })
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
        ProjectionError::SchemaMissing(message)
        | ProjectionError::SchemaInvalid(message)
        | ProjectionError::SchemaUnsafe(message)
        | ProjectionError::SchemaDrift(message)
        | ProjectionError::OutputSchemaInvalid(message) => ToolSourceError::Invalid(message),
    }
}
