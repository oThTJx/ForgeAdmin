//! Durable workflow runtime helpers (ADR-aligned; no Temporal types).

mod activity;
mod error;
mod manager;

pub use activity::{ActivityOutcome, ActivityRunner};
pub use error::{WorkflowResult, WorkflowRuntimeError};
pub use forge_contracts::workflow::{
    ActivityDefinition, ActivityInvocation, IdempotencyClass, StartWorkflow, WorkflowDefinition,
    WorkflowEngine, WorkflowError, WorkflowFuture, WorkflowHandle, WorkflowSignal, WorkflowStatus,
};
pub use manager::MemoryWorkflowEngine;
