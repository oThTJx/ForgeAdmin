//! Module execution context for typed cross-module calls.

use super::authz::Identity;
use super::error::{CoreError, CoreResult};
use super::id::{ModuleId, TenantId};

/// Who initiated a module call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActorKind {
    User,
    Job,
    Agent,
    System { module: ModuleId },
}

/// Typed execution context shared by `-api` methods and Capability invokers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleContext {
    pub identity: Identity,
    pub tenant: Option<TenantId>,
    pub trace_id: String,
    pub actor: ActorKind,
}

impl ModuleContext {
    /// System actor context owned by a Module (never a user principal).
    pub fn system(module: ModuleId, trace_id: impl Into<String>) -> Self {
        Self {
            identity: Identity::default(),
            tenant: None,
            trace_id: trace_id.into(),
            actor: ActorKind::System { module },
        }
    }

    /// Require a human user actor; system/job/agent fail closed.
    pub fn require_user(&self) -> CoreResult<&Identity> {
        match self.actor {
            ActorKind::User => Ok(&self.identity),
            ActorKind::System { .. } => Err(CoreError::Message(
                "require_user rejected system actor".into(),
            )),
            ActorKind::Job => Err(CoreError::Message(
                "require_user rejected job actor".into(),
            )),
            ActorKind::Agent => Err(CoreError::Message(
                "require_user rejected agent actor".into(),
            )),
        }
    }
}
