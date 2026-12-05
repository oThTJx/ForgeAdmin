//! Agent capability (ADR-009). Optional — Kernel does not depend on this crate.
//!
//! Tool authorization reuses ADR-002 Action dimension (`can_invoke` / permission codes).
//! Runs never hold Data transactions across tools.

mod approval;
mod capability_tool;
mod checkpoint;
mod error;
mod guardrail;
mod handoff;
mod memory;
mod model;
mod run_context;
mod runner;
mod stream;
mod tool;
mod trace;

pub use approval::{
    recover_after_crash, schema_for, ApprovalExecutor, CountingTool, ToolApproval,
    ToolApprovalDecision,
};
pub use capability_tool::{
    capability_tools, invoke_capability_tool, ApprovalRequirement, CapabilityTool, ProjectionError,
    ProjectionErrorCode,
};
pub use checkpoint::{Checkpoint, Checkpointer, MemoryCheckpointer};
pub use error::{AgentError, AgentResult};
pub use guardrail::{
    enforce, DenySubstring, Guardrail, GuardrailKind, GuardrailResult, RedactKeys,
};
pub use handoff::Handoff;
pub use memory::ConversationMemory;
pub use model::{FileAgentRunStore, MemoryAgentRunStore};
pub use run_context::{AgentRunContext, SharedRunContext};
pub use runner::{AgentRunner, PlannedStep, Planner, RunResult, ScriptPlanner, StepRecord};
pub use stream::{AgentStreamBuffer, AgentStreamEvent};
pub use tool::{
    AgentPrincipal, RegisteredTool, ToolContext, ToolDefinition, ToolFuture, ToolHandler,
    ToolRegistry,
};
pub use trace::{MemoryTrace, TraceEvent, TraceSink};

/// Stable Agent contracts (re-exported; defined in `forge-contracts`).
pub use forge_contracts::agent::{
    AgentContractError, AgentContractResult, AgentMessage, AgentRunState, AgentRunStatus,
    AgentRunStore, AgentStep, ApprovalDecision, ApprovalEntry, ApprovalState, ModelFuture,
    ModelGateway, ModelRequest, ModelResponse, PendingToolCall, TokenUsage, ToolExecutionLedger,
    ToolExecutionRecord, ToolExecutionStatus, ToolSchema, AGENT_RUN_FORMAT,
};
