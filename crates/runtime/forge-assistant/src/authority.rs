//! Trusted assistant authority + durable run metadata (Task 7).

use forge_agent::{AgentRunState, ToolOrigin};
use forge_contracts::capability::TenantScope;
use serde::{Deserialize, Serialize};

use crate::profile::{AssistantProfile, Audience};
use crate::tool_source::AssistantAuthority;

/// Versioned metadata key under `AgentRunState.metadata`.
pub const ASSISTANT_RUN_METADATA_KEY: &str = "assistant.run_metadata.v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssistantRunMetadata {
    pub actor_user_id: String,
    pub tenant: TenantScope,
    pub scope_key: String,
    pub permission_version: u64,
    pub permissions: Vec<String>,
    pub allowed_tools: Vec<String>,
    pub profile_id: String,
    pub audience: Audience,
    pub conversation_id: String,
}

impl AssistantRunMetadata {
    pub fn from_authority(
        authority: &AssistantAuthority,
        conversation_id: impl Into<String>,
    ) -> Self {
        Self {
            actor_user_id: authority.actor_user_id.clone(),
            tenant: authority.tenant.clone(),
            scope_key: authority.tenant.scope_key(),
            permission_version: authority.permission_version,
            permissions: authority.permissions.clone(),
            allowed_tools: authority.allowed_tools.clone(),
            profile_id: authority.profile_id.clone(),
            audience: authority.audience,
            conversation_id: conversation_id.into(),
        }
    }

    pub fn store_into(&self, state: &mut AgentRunState) -> Result<(), String> {
        let value = serde_json::to_value(self).map_err(|e| e.to_string())?;
        state
            .metadata
            .insert(ASSISTANT_RUN_METADATA_KEY.to_string(), value);
        Ok(())
    }

    pub fn load_from(state: &AgentRunState) -> Result<Self, String> {
        let raw = state
            .metadata
            .get(ASSISTANT_RUN_METADATA_KEY)
            .ok_or_else(|| "assistant run metadata missing".to_string())?;
        serde_json::from_value(raw.clone()).map_err(|e| e.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ResumeAuthorityError {
    #[error("actor mismatch")]
    ActorMismatch,
    #[error("tenant mismatch")]
    TenantMismatch,
    #[error("permission version mismatch")]
    PermissionVersionMismatch,
    #[error("tool not allowlisted: {0}")]
    ToolNotAllowlisted(String),
    #[error("missing capability permission: {0}")]
    MissingPermission(String),
    #[error("capability version drift for {0}")]
    CapabilityVersionDrift(String),
    #[error("audience/profile mismatch")]
    AudienceMismatch,
    #[error("invalid metadata: {0}")]
    InvalidMetadata(String),
}

/// Compare a freshly authenticated authority against durable run metadata.
pub fn assert_resume_authority(
    stored: &AssistantRunMetadata,
    current: &AssistantAuthority,
    profile: &AssistantProfile,
) -> Result<(), ResumeAuthorityError> {
    if stored.actor_user_id != current.actor_user_id {
        return Err(ResumeAuthorityError::ActorMismatch);
    }
    if stored.tenant != current.tenant {
        return Err(ResumeAuthorityError::TenantMismatch);
    }
    if stored.permission_version != current.permission_version {
        return Err(ResumeAuthorityError::PermissionVersionMismatch);
    }
    if stored.audience != current.audience || stored.profile_id != current.profile_id {
        return Err(ResumeAuthorityError::AudienceMismatch);
    }
    if stored.audience != profile.audience || stored.profile_id != profile.id {
        return Err(ResumeAuthorityError::AudienceMismatch);
    }
    Ok(())
}

/// Re-check a pending capability tool against live catalog + allowlist + perms.
pub fn assert_tool_still_authorized(
    authority: &AssistantAuthority,
    tool_name: &str,
    permission: &str,
    frozen_origin: &ToolOrigin,
    live_origin: &ToolOrigin,
) -> Result<(), ResumeAuthorityError> {
    if !authority.allowed_tools.iter().any(|t| t == tool_name) {
        return Err(ResumeAuthorityError::ToolNotAllowlisted(tool_name.into()));
    }
    if !forge_kernel::core::permissions_grant(
        authority.permissions.iter().map(String::as_str),
        permission,
    ) {
        return Err(ResumeAuthorityError::MissingPermission(permission.into()));
    }
    match (frozen_origin, live_origin) {
        (
            ToolOrigin::Capability {
                id: a,
                version: va,
            },
            ToolOrigin::Capability {
                id: b,
                version: vb,
            },
        ) if a == b => {
            if va != vb {
                return Err(ResumeAuthorityError::CapabilityVersionDrift(a.clone()));
            }
        }
        (a, b) if a != b => {
            return Err(ResumeAuthorityError::CapabilityVersionDrift(
                tool_name.into(),
            ));
        }
        _ => {}
    }
    Ok(())
}

/// Strip forged tenant fields from model-supplied tool arguments.
pub fn strip_forged_tenant_args(mut args: serde_json::Value) -> serde_json::Value {
    if let Some(obj) = args.as_object_mut() {
        obj.remove("tenant_id");
        obj.remove("tenant");
        obj.remove("forge.tenant_id");
    }
    args
}
