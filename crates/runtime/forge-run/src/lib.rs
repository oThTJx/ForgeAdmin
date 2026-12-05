//! Durable agent runs (Plan 5). Feature-gated in the host as `agent-run`.

mod artifact;
mod contribution;
mod lifecycle;
mod local;
mod memory;
pub mod pg;
mod retention;
mod review;
mod state;
mod step;
mod trigger;
#[cfg(feature = "agent-run-temporal")]
mod workflow;

pub use artifact::{
    artifact_object_key, ArtifactError, Citation, NewArtifact, RunArtifactStore, StoredArtifact,
};
pub use contribution::RunKindContribution;
pub use forge_contracts::run::{
    AgentRun, ArtifactRef, NewRun, RunError, RunId, RunStatus, RunStore,
};
pub use lifecycle::RunLifecycleStore;
pub use local::{LocalRunner, RunnerError};
pub use memory::MemoryRunStore;
#[cfg(feature = "postgres")]
pub use pg::PgRunStore;
pub use pg::SCHEMA_SQL as AGENT_RUN_SCHEMA_SQL;
pub use retention::{apply_retention, RetentionPolicy, RetentionReport};
pub use review::{ReviewError, ReviewItem, ReviewQueue};
pub use state::assert_transition;
pub use step::{step_idempotency_key, RunStep, StepError, StepOutput};
#[cfg(feature = "postgres")]
pub use trigger::PgDedupe;
pub use trigger::{
    DedupeIndex, MemoryDedupe, RunTrigger, TriggerError, TriggerRequest, TriggerResult,
};
#[cfg(feature = "agent-run-temporal")]
pub use workflow::{RunWorkflow, RunWorkflowError};
