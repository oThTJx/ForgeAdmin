//! Agent capability (ADR-009). Optional — Kernel does not depend on this crate.
//!
//! Tool authorization reuses ADR-002 Action dimension (`can_invoke` / permission codes).
//! Runs never hold Data transactions across tools.

mod checkpoint;
mod contribution;
mod error;
mod runner;
mod tool;
mod trace;

pub use checkpoint::{Checkpoint, Checkpointer, MemoryCheckpointer};
pub use contribution::AgentContribution;
pub use error::{AgentError, AgentResult};
pub use runner::{AgentRunner, PlannedStep, Planner, RunResult, ScriptPlanner, StepRecord};
pub use tool::{
    AgentPrincipal, RegisteredTool, ToolContext, ToolDefinition, ToolFuture, ToolHandler,
    ToolRegistry,
};
pub use trace::{BoundedTrace, MemoryTrace, TraceEvent, TraceSink};
