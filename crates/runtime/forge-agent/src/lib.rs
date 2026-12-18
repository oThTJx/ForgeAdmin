//! Agent capability (ADR-009). Optional — Kernel does not depend on this crate.
//!
//! Tool authorization reuses ADR-002 Action dimension (`can_invoke` / permission codes).
//! Runs never hold Data transactions across tools.

mod approval;
mod capability_tool;
mod driver;
mod effect;
mod error;
mod event_sink;
mod guardrail;
mod handoff;
mod memory;
mod model;
mod run_context;
mod tool;
mod trace;
mod transition;

pub use approval::{
    recover_after_crash, revalidate_approval, schema_for, ApprovalAction, ApprovalExecutor,
    ApprovalStale, CountingTool, DrainOutcome,
};
pub use capability_tool::{
    capability_tools, invoke_capability_tool, strip_forged_tenant_args, validate_capability_input,
    validate_capability_output, ApprovalRequirement, CapabilityTool, CapabilityToolSet,
    ProjectionError, ProjectionErrorCode,
};
pub use driver::{
    AgentDriver, DriverLimits, DriverOutcome, EffectOutbox, MemoryModelAttemptStore, NeverCancel,
    RunControl,
};
pub use effect::{pending_effects_for, tool_idempotency_key};
pub use error::{AgentError, AgentResult};
pub use event_sink::{AgentEventSink, MemoryEventSink};
pub use guardrail::{
    enforce, wrap_untrusted, DenySubstring, Guardrail, GuardrailKind, GuardrailResult,
    GuardrailSet, RedactKeys,
};
pub use handoff::Handoff;
pub use memory::ConversationMemory;
pub use model::{FileAgentRunStore, MemoryAgentRunStore, ModelTurnStream, StreamingModelGateway};
pub use run_context::{AgentRunContext, SharedRunContext};
pub use tool::{
    AgentPrincipal, IdempotencySupport, RegisteredTool, ToolContext, ToolDefinition, ToolFuture,
    ToolHandler, ToolRegistry,
};
pub use trace::{MemoryTrace, TraceEvent, TraceSink};
pub use transition::{reduce, AgentTransition, AgentTransitionError, TransitionResult};

/// Stable Agent contracts (re-exported; defined in `forge-contracts`).
///
/// [`AgentStreamEvent`] has exactly one definition — the contracts one, tagged
/// `kind`/`payload` and keyed by `attempt_id` / `tool_call_key`. Runtime code
/// must not redefine it.
pub use forge_contracts::agent::{
    AgentApprovalPolicy, AgentContractError, AgentContractResult, AgentEffect, AgentMessage,
    AgentRole, AgentRunClaim, AgentRunState, AgentRunStatus, AgentRunStore, AgentStreamEvent,
    ApprovalDecision, ApprovalEntry, ApprovalState, FencingToken, ModelFuture, ModelGateway,
    ModelRequest, ModelResponse, ModelTurnEvent, PendingEffect, PendingToolCall, TokenUsage,
    ToolCallKey, ToolContractFingerprint, ToolExecutionLedger, ToolExecutionRecord,
    ToolExecutionStatus, ToolOrigin, ToolSchema, AGENT_RUN_FORMAT,
};
