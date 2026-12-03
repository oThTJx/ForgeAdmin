//! Agent run-state, model gateway, and tool ledger contracts.

mod error;
mod model;
pub mod run_state;

pub use error::{AgentContractError, AgentContractResult};
pub use model::{
    AgentMessage, ModelFuture, ModelGateway, ModelRequest, ModelResponse, PendingToolCall,
    TokenUsage, ToolSchema,
};
pub use run_state::{
    AgentRunState, AgentRunStatus, AgentRunStore, AgentStep, AgentStoreFuture, ApprovalDecision,
    ApprovalEntry, ApprovalState, ToolExecutionLedger, ToolExecutionRecord, ToolExecutionStatus,
    AGENT_RUN_FORMAT,
};
