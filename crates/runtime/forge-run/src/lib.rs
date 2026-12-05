//! Durable agent runs (Plan 5). Feature-gated in the host as `agent-run`.

mod memory;
pub mod pg;
mod state;

pub use forge_contracts::run::{
    AgentRun, ArtifactRef, NewRun, RunError, RunId, RunStatus, RunStore,
};
pub use memory::MemoryRunStore;
pub use state::assert_transition;
