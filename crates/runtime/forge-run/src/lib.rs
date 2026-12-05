//! Durable agent runs (Plan 5). Feature-gated in the host as `agent-run`.

mod artifact;
mod local;
mod memory;
pub mod pg;
mod state;
mod step;
#[cfg(feature = "agent-run-temporal")]
mod workflow;

pub use artifact::{
    artifact_object_key, ArtifactError, Citation, NewArtifact, RunArtifactStore, StoredArtifact,
};
pub use forge_contracts::run::{
    AgentRun, ArtifactRef, NewRun, RunError, RunId, RunStatus, RunStore,
};
pub use local::{LocalRunner, RunnerError};
pub use memory::MemoryRunStore;
pub use state::assert_transition;
pub use step::{step_idempotency_key, RunStep, StepError, StepOutput};
#[cfg(feature = "agent-run-temporal")]
pub use workflow::{RunWorkflow, RunWorkflowError};
