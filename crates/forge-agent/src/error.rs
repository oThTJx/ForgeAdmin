use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AgentError {
    #[error("cancelled")]
    Cancelled,

    #[error("tool denied: {0}")]
    ToolDenied(&'static str),

    #[error("unknown tool: {0}")]
    UnknownTool(String),

    #[error("tool failed: {0}")]
    ToolFailed(String),

    #[error("checkpoint: {0}")]
    Checkpoint(String),

    #[error("{0}")]
    Message(String),
}

pub type AgentResult<T> = Result<T, AgentError>;
