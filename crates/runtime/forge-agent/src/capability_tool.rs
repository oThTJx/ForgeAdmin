//! Capability → Agent Tool projection (Plan 4A).
//!
//! Tool name = capability id. Policy is re-checked once via the catalog binding.

use forge_compose::CapabilityCatalog;
use forge_contracts::capability::{
    CapabilityInvokeContext, CapabilityKind, EffectClass, IdempotencyClass,
};
use serde_json::Value;

use crate::tool::{AgentPrincipal, ToolDefinition};

/// Approval gate required before a projected tool may run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalRequirement {
    None,
    Confirm,
    Approval,
}

/// Agent Tool projected from a contribution-bound Capability.
#[derive(Debug, Clone)]
pub struct CapabilityTool {
    pub capability_id: String,
    pub version: semver::Version,
    pub definition: ToolDefinition,
    pub effect: EffectClass,
    pub approval: ApprovalRequirement,
    pub idempotency: IdempotencyClass,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectionErrorCode {
    CapabilityMissing,
    KindUnsupported,
    ApprovalRequired,
    IdempotencyRequired,
    PolicyUnknown,
}

impl ProjectionErrorCode {
    pub fn as_code(self) -> &'static str {
        match self {
            Self::CapabilityMissing => "PROJECTION_CAPABILITY_MISSING",
            Self::KindUnsupported => "PROJECTION_KIND_UNSUPPORTED",
            Self::ApprovalRequired => "PROJECTION_APPROVAL_REQUIRED",
            Self::IdempotencyRequired => "PROJECTION_IDEMPOTENCY_REQUIRED",
            Self::PolicyUnknown => "PROJECTION_POLICY_UNKNOWN",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectionError {
    CapabilityMissing(String),
    KindUnsupported(String),
    ApprovalRequired(String),
    IdempotencyRequired(String),
    PolicyUnknown(String),
}

impl ProjectionError {
    pub fn code(&self) -> ProjectionErrorCode {
        match self {
            Self::CapabilityMissing(_) => ProjectionErrorCode::CapabilityMissing,
            Self::KindUnsupported(_) => ProjectionErrorCode::KindUnsupported,
            Self::ApprovalRequired(_) => ProjectionErrorCode::ApprovalRequired,
            Self::IdempotencyRequired(_) => ProjectionErrorCode::IdempotencyRequired,
            Self::PolicyUnknown(_) => ProjectionErrorCode::PolicyUnknown,
        }
    }

    pub fn as_code(&self) -> &'static str {
        self.code().as_code()
    }
}

impl std::fmt::Display for ProjectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CapabilityMissing(id) => write!(f, "capability `{id}` missing"),
            Self::KindUnsupported(msg) => write!(f, "unsupported kind: {msg}"),
            Self::ApprovalRequired(id) => write!(f, "approval required for `{id}`"),
            Self::IdempotencyRequired(id) => write!(f, "idempotency required for `{id}`"),
            Self::PolicyUnknown(msg) => write!(f, "policy: {msg}"),
        }
    }
}

impl std::error::Error for ProjectionError {}

/// Derive Agent tools from the Capability catalog (Command/Query only).
pub fn capability_tools(
    catalog: &CapabilityCatalog,
) -> Result<Vec<CapabilityTool>, ProjectionError> {
    let mut out = Vec::new();
    for entry in catalog.iter() {
        let desc = entry.binding.descriptor();
        match desc.kind {
            CapabilityKind::Command | CapabilityKind::Query => {}
            CapabilityKind::Event => {
                return Err(ProjectionError::KindUnsupported(format!(
                    "capability `{}` is Event; Tool projection requires Command/Query",
                    desc.id
                )));
            }
        }
        let permission = desc
            .policy
            .permissions
            .first()
            .cloned()
            .unwrap_or_else(|| format!("{}.access", desc.id));
        let approval = approval_for_effect(desc.effect);
        let idempotent = matches!(
            desc.idempotency,
            IdempotencyClass::Supported | IdempotencyClass::Required
        );
        // Fail closed at projection time for destructive without Required.
        if desc.effect == EffectClass::Destructive
            && desc.idempotency != IdempotencyClass::Required
        {
            return Err(ProjectionError::IdempotencyRequired(desc.id.clone()));
        }
        out.push(CapabilityTool {
            capability_id: desc.id.clone(),
            version: desc.version.clone(),
            definition: ToolDefinition::new(&desc.id, permission).idempotent(idempotent),
            effect: desc.effect,
            approval,
            idempotency: desc.idempotency,
        });
    }
    out.sort_by(|a, b| a.capability_id.cmp(&b.capability_id));
    Ok(out)
}

fn approval_for_effect(effect: EffectClass) -> ApprovalRequirement {
    match effect {
        EffectClass::ReadOnly => ApprovalRequirement::None,
        EffectClass::Mutating | EffectClass::External => ApprovalRequirement::Confirm,
        EffectClass::Destructive => ApprovalRequirement::Approval,
    }
}

/// Invoke a projected tool through the catalog binding (single policy check site).
pub async fn invoke_capability_tool(
    catalog: &CapabilityCatalog,
    tool: &CapabilityTool,
    ctx: CapabilityInvokeContext,
    args: Value,
    principal: &AgentPrincipal,
) -> Result<Value, ProjectionError> {
    let entry = catalog
        .get(&tool.capability_id)
        .ok_or_else(|| ProjectionError::CapabilityMissing(tool.capability_id.clone()))?;

    // Effect / approval / idempotency gates before handler side effects.
    if matches!(
        tool.effect,
        EffectClass::Mutating | EffectClass::External | EffectClass::Destructive
    ) && tool.approval == ApprovalRequirement::None
    {
        return Err(ProjectionError::ApprovalRequired(tool.capability_id.clone()));
    }
    if tool.effect == EffectClass::Destructive
        && tool.idempotency != IdempotencyClass::Required
    {
        return Err(ProjectionError::IdempotencyRequired(
            tool.capability_id.clone(),
        ));
    }

    if !principal.has_permission(&tool.definition.permission) {
        return Err(ProjectionError::PolicyUnknown(format!(
            "missing permission `{}`",
            tool.definition.permission
        )));
    }

    entry
        .binding
        .invoker()
        .invoke(ctx, args)
        .await
        .map_err(|e| ProjectionError::PolicyUnknown(e.to_string()))
}
