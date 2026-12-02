//! Agent contract errors (persistent-envelope safe; no provider types).

use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum AgentContractError {
    #[error("unknown agent run format version: {0}")]
    UnknownFormatVersion(u32),

    #[error("invalid agent run transition: {0}")]
    InvalidTransition(String),

    #[error("agent run not found: {0}")]
    RunNotFound(String),

    #[error("tool ledger: {0}")]
    ToolLedger(String),

    #[error("approval required for tool call {0}")]
    ApprovalRequired(String),

    #[error("agent cancelled")]
    Cancelled,

    #[error("agent failed: {0}")]
    Failed(String),

    #[error("serde: {0}")]
    Serde(String),

    #[error("{0}")]
    Message(String),
}

pub type AgentContractResult<T> = Result<T, AgentContractError>;
