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

    /// Schema-only registry (tests that inject their own handlers).
    pub fn into_registry(self) -> ToolRegistry {
        let mut registry = ToolRegistry::new();
        for tool in self.tools.into_values() {
            registry.register(tool.to_definition(), Arc::new(NoopHandler));
        }
        registry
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

struct NoopHandler;

impl forge_agent::ToolHandler for NoopHandler {
    fn invoke<'a>(
        &'a self,
        _ctx: forge_agent::ToolContext<'a>,
    ) -> forge_agent::ToolFuture<'a> {
        Box::pin(async {
            Err(forge_agent::AgentError::Message(
                "assistant tools execute via ToolSource, not ToolRegistry handlers".into(),
            ))
        })
    }
}

struct SourceBackedHandler {
    catalog: Arc<AssistantToolCatalog>,
    tool_name: String,
}

impl forge_agent::ToolHandler for SourceBackedHandler {
    fn invoke<'a>(
        &'a self,
        ctx: forge_agent::ToolContext<'a>,
    ) -> forge_agent::ToolFuture<'a> {
        Box::pin(async move {
            let source = self
                .catalog
                .source_for(&self.tool_name)
                .ok_or_else(|| {
                    forge_agent::AgentError::UnknownTool(self.tool_name.clone())
                })?;
            let run_id = ctx
                .principal
                .identity
                .attrs
                .get("assistant.run_id")
                .unwrap_or("")
                .to_string();
            let profile_id = ctx
                .principal
                .identity
                .attrs
                .get("assistant.profile_id")
                .unwrap_or("")
                .to_string();
            let audience = ctx
                .principal
                .identity
                .attrs
                .get(crate::sources::AUDIENCE_ATTR)
                .and_then(Audience::parse)
                .unwrap_or(Audience::Operator);
            let tenant = crate::read_tenant_scope_from_identity(&ctx.principal.identity)
                .map_err(forge_agent::AgentError::Message)?;
            let tool_call_key = ToolCallKey(
                ctx.tool_call_key
                    .unwrap_or("turn:0:call:missing")
                    .to_string(),
            );
            let exec = ToolExecutionContext {
                identity: ctx.principal.identity.clone(),
                tenant,
                actor: ActorKind::Agent,
                run_id,
                tool_call_key,
                idempotency_key: ctx.idempotency_key.unwrap_or("").to_string(),
                trace_id: ctx
                    .principal
                    .identity
                    .attrs
                    .get("assistant.trace_id")
                    .unwrap_or("")
                    .to_string(),
                deadline_unix_ms: None,
                cancellation: ctx.cancel.clone(),
                profile_id,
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

/// Test/fixture AssistantTool with a strict empty-object schema.
pub fn assistant_tool_fixture(
    name: &str,
    source_key: &str,
    effect: EffectClass,
) -> AssistantTool {
    let approval = match effect {
        EffectClass::ReadOnly => AgentApprovalPolicy::None,
        EffectClass::Mutating | EffectClass::External => AgentApprovalPolicy::ConfirmByActor,
        EffectClass::Destructive => AgentApprovalPolicy::IndependentReview,
    };
    let idempotency = match effect {
        EffectClass::ReadOnly => IdempotencySupport::Unsupported,
        EffectClass::Destructive => IdempotencySupport::NaturalKey,
        _ => IdempotencySupport::LocalKey,
    };
    let schema = builtin_tool_schema(
        name,
        &format!("fixture tool {name}"),
        serde_json::json!({"type": "object", "properties": {}, "additionalProperties": false}),
        name,
        effect,
        approval,
        idempotency,
        ToolOrigin::BuiltIn {
            name: name.to_string(),
        },
    );
    AssistantTool {
        schema,
        source_key: source_key.to_string(),
        permission: name.to_string(),
        effect,
        idempotency,
    }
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
