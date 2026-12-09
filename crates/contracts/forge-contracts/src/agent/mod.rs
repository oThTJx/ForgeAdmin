//! Agent run-state, model gateway, and tool ledger contracts.

mod error;
mod model;
pub mod run_state;

pub use error::{AgentContractError, AgentContractResult};
pub use model::{
    AgentApprovalPolicy, AgentMessage, AgentRole, ModelFuture, ModelGateway, ModelRequest,
    ModelResponse, ModelTurnEvent, PendingToolCall, TokenUsage, ToolCallKey,
    ToolContractFingerprint, ToolOrigin, ToolSchema,
};
pub use run_state::{
    AgentEffect, AgentRunClaim, AgentRunState, AgentRunStatus, AgentRunStore,
    AgentStoreFuture, AgentStreamEvent, ApprovalDecision, ApprovalEntry, ApprovalState,
    EffectStatus, FencingToken, ModelAttempt, ModelAttemptStatus, ModelAttemptStore, PendingEffect,
    ToolExecutionLedger, ToolExecutionRecord, ToolExecutionStatus, VersionedStoreFuture,
    AGENT_RUN_FORMAT, DEFAULT_APPROVAL_TTL_SECS,
};
