//! ToolSource contract for assistant composition (source-neutral projection).

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use forge_agent::{
    AgentApprovalPolicy, IdempotencySupport, ToolDefinition, ToolOrigin, ToolRegistry, ToolSchema,
};
use forge_contracts::agent::ToolCallKey;
use forge_contracts::capability::EffectClass;
pub use forge_contracts::capability::TenantScope;
use forge_kernel::core::{ActorKind, Cancellation, Identity};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::profile::{AssistantProfile, Audience};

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
    #[error("duplicate tool `{0}`")]
    DuplicateTool(String),
    #[error("remote uncertain: {0}")]
    RemoteUncertain(String),
}

#[derive(Debug, Clone)]
pub struct AssistantAuthority {
    pub actor_user_id: String,
    pub tenant: TenantScope,
    pub permission_version: u64,
    pub permissions: Vec<String>,
    pub allowed_tools: Vec<String>,
    pub profile_id: String,
    pub audience: Audience,
}

#[derive(Debug, Clone)]
pub struct AssistantTool {
    pub schema: ToolSchema,
    pub source_key: String,
    pub permission: String,
    pub effect: EffectClass,
    pub idempotency: IdempotencySupport,
}

impl AssistantTool {
    pub fn name(&self) -> &str {
        &self.schema.name
    }

    pub fn is_mutating(&self) -> bool {
        self.effect != EffectClass::ReadOnly
    }

    pub fn to_definition(&self) -> ToolDefinition {
        ToolDefinition::from_schema(
            self.schema.clone(),
            self.permission.clone(),
            self.idempotency,
        )
    }
}

#[derive(Debug, Clone)]
pub struct ToolExecutionContext {
    pub identity: Identity,
    pub tenant: TenantScope,
    pub actor: ActorKind,
    pub run_id: String,
    pub tool_call_key: ToolCallKey,
    pub idempotency_key: String,
    pub trace_id: String,
    pub deadline_unix_ms: Option<u64>,
    pub cancellation: Cancellation,
    pub profile_id: String,
    pub audience: Audience,
}

pub trait ToolSource: Send + Sync {
    fn source_key(&self) -> &'static str;

    fn project(
        &self,
        profile: &AssistantProfile,
        authority: &AssistantAuthority,
    ) -> Result<Vec<AssistantTool>, ToolSourceError>;

    fn invoke<'a>(
        &'a self,
        ctx: ToolExecutionContext,
        call: ToolCall,
    ) -> Pin<Box<dyn Future<Output = Result<ToolResult, ToolSourceError>> + Send + 'a>>;
}

pub struct AssistantToolCatalog {
    tools: BTreeMap<String, AssistantTool>,
    sources: Vec<Arc<dyn ToolSource>>,
}

impl AssistantToolCatalog {
    pub fn project(
        profile: &AssistantProfile,
        authority: &AssistantAuthority,
        sources: Vec<Arc<dyn ToolSource>>,
    ) -> Result<Self, ToolSourceError> {
        // Empty tools allowlist means no tools (explicit opt-in).
        if profile.tools.is_empty() {
            return Ok(Self {
                tools: BTreeMap::new(),
                sources,
            });
        }
        let mut tools = BTreeMap::new();
        for source in &sources {
            if !profile.sources.iter().any(|s| s == source.source_key()) {
                continue;
            }
            for tool in source.project(profile, authority)? {
                if !authority.allowed_tools.is_empty()
                    && !authority.allowed_tools.iter().any(|t| t == tool.name())
                {
                    continue;
                }
                if !profile.tools.iter().any(|t| t == tool.name()) {
                    continue;
                }
                if tools.contains_key(tool.name()) {
                    return Err(ToolSourceError::DuplicateTool(tool.name().to_string()));
                }
                // Destructive tools require IndependentReview on the schema.
                if tool.effect == EffectClass::Destructive
                    && tool.schema.approval != AgentApprovalPolicy::IndependentReview
                {
                    return Err(ToolSourceError::Invalid(format!(
                        "destructive tool `{}` lacks independent-reviewer path",
                        tool.name()
                    )));
                }
                tools.insert(tool.name().to_string(), tool);
            }
        }
        Ok(Self { tools, sources })
    }

    pub fn schemas(&self) -> Vec<ToolSchema> {
        self.tools.values().map(|t| t.schema.clone()).collect()
    }

    pub fn get(&self, name: &str) -> Option<&AssistantTool> {
        self.tools.get(name)
    }

    pub fn iter(&self) -> impl Iterator<Item = &AssistantTool> {
        self.tools.values()
    }

    pub fn source_for<'a>(&'a self, name: &str) -> Option<&'a Arc<dyn ToolSource>> {
        let tool = self.tools.get(name)?;
        self.sources
            .iter()
            .find(|s| s.source_key() == tool.source_key)
    }

    /// Product registry: each tool invokes its `ToolSource` with trusted context attrs.
    pub fn into_driving_registry(self) -> ToolRegistry {
        let defs: Vec<(String, ToolDefinition)> = self
            .tools
            .values()
            .map(|t| (t.name().to_string(), t.to_definition()))
            .collect();
        let catalog = Arc::new(self);
        let mut registry = ToolRegistry::new();
        for (name, def) in defs {
            registry.register(
                def,
                Arc::new(SourceBackedHandler {
                    catalog: Arc::clone(&catalog),
                    tool_name: name,
                }),
            );
        }
        registry
    }
}

struct SourceBackedHandler {
    catalog: Arc<AssistantToolCatalog>,
    tool_name: String,
}

impl forge_agent::ToolHandler for SourceBackedHandler {
    fn invoke<'a>(&'a self, ctx: forge_agent::ToolContext<'a>) -> forge_agent::ToolFuture<'a> {
        Box::pin(async move {
            let source = self
                .catalog
                .source_for(&self.tool_name)
                .ok_or_else(|| forge_agent::AgentError::UnknownTool(self.tool_name.clone()))?;
            let run_id = required_attr(ctx.principal, "assistant.run_id", "assistant run id")?;
            let profile_id = required_attr(
                ctx.principal,
                "assistant.profile_id",
                "assistant profile id",
            )?;
            let audience_raw = required_attr(
                ctx.principal,
                crate::sources::AUDIENCE_ATTR,
                "assistant audience",
            )?;
            let audience = Audience::parse(audience_raw).ok_or_else(|| {
                forge_agent::AgentError::Message(format!(
                    "invalid assistant audience `{audience_raw}`"
                ))
            })?;
            // Turn path already resolved TenantScope into identity: stamps
            // TENANT_ATTR for Tenant(...), omits it for Global. Do not re-invent
            // TenantMode from claim presence (that forced Global → default).
            let tenant = crate::TenantScope::from_raw(forge_kernel::core::identity_tenant(
                &ctx.principal.identity,
            ))
            .map_err(forge_agent::AgentError::Message)?;
            let tool_call_key = ctx.tool_call_key.ok_or_else(|| {
                forge_agent::AgentError::Message(format!(
                    "tool call key missing for `{}`",
                    self.tool_name
                ))
            })?;
            let idempotency_key = ctx.idempotency_key.ok_or_else(|| {
                forge_agent::AgentError::Message(format!(
                    "idempotency key missing for `{}`",
                    self.tool_name
                ))
            })?;
            let trace_id =
                required_attr(ctx.principal, "assistant.trace_id", "assistant trace id")?;
            let exec = ToolExecutionContext {
                identity: ctx.principal.identity.clone(),
                tenant,
                actor: ActorKind::Agent,
                run_id: run_id.to_string(),
                tool_call_key: ToolCallKey(tool_call_key.to_string()),
                idempotency_key: idempotency_key.to_string(),
                trace_id: trace_id.to_string(),
                deadline_unix_ms: None,
                cancellation: ctx.cancel.clone(),
                profile_id: profile_id.to_string(),
                audience,
            };
            let result = source
                .invoke(
                    exec,
                    ToolCall {
                        name: self.tool_name.clone(),
                        arguments: ctx.input,
                    },
                )
                .await
                .map_err(|e| forge_agent::AgentError::Message(e.to_string()))?;
            Ok(result.value)
        })
    }
}

fn required_attr<'a>(
    principal: &'a forge_agent::AgentPrincipal,
    key: &str,
    label: &str,
) -> Result<&'a str, forge_agent::AgentError> {
    principal
        .identity
        .attrs
        .get(key)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| forge_agent::AgentError::Message(format!("{label} missing")))
}

/// Helper for docs/MCP built-in schemas.
pub fn builtin_tool_schema(
    name: &str,
    description: &str,
    parameters: Value,
    permission: &str,
    effect: EffectClass,
    approval: AgentApprovalPolicy,
    idempotency: IdempotencySupport,
    origin: ToolOrigin,
) -> ToolSchema {
    ToolSchema::from_parts(
        name,
        description,
        parameters,
        None,
        origin,
        approval,
        permission,
        match effect {
            EffectClass::ReadOnly => "ReadOnly",
            EffectClass::Mutating => "Mutating",
            EffectClass::Destructive => "Destructive",
            EffectClass::External => "External",
        },
        idempotency.as_str(),
    )
}
