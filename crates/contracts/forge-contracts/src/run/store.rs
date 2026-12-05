//! Run persistence contracts (Plan 5).

use forge_kernel::core::{Identity, TenantId};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::state::RunStatus;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RunId(pub String);

impl RunId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for RunId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactRef {
    pub id: String,
    pub name: String,
    pub version: u32,
}

#[derive(Debug, Clone)]
pub struct NewRun {
    pub kind: String,
    pub input: Value,
    pub created_by: Identity,
    pub tenant: Option<TenantId>,
    /// Optional client-supplied id for idempotent create.
    pub idempotency_key: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AgentRun {
    pub id: RunId,
    pub kind: String,
    pub status: RunStatus,
    pub input: Value,
    pub current_step: u32,
    pub artifacts: Vec<ArtifactRef>,
    pub created_by: Identity,
    pub tenant: Option<TenantId>,
    pub last_checkpoint: Option<Value>,
}

#[derive(Debug, thiserror::Error, Clone, PartialEq, Eq)]
pub enum RunError {
    #[error("run not found")]
    NotFound,
    #[error("illegal transition {from:?} → {to:?}")]
    IllegalTransition { from: RunStatus, to: RunStatus },
    #[error("conflict: {0}")]
    Conflict(String),
}

/// Persist and transition durable agent runs. Implementations must CAS on status.
pub trait RunStore: Send + Sync {
    fn create(&self, run: NewRun) -> Result<RunId, RunError>;
    fn load(&self, id: &RunId) -> Result<AgentRun, RunError>;
    fn transition(&self, id: &RunId, expected: RunStatus, next: RunStatus) -> Result<(), RunError>;
    fn checkpoint(&self, id: &RunId, step: u32, output: Value) -> Result<(), RunError>;
    fn add_artifact(&self, id: &RunId, artifact: ArtifactRef) -> Result<(), RunError>;
}
