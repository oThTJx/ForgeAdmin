//! Next step emitted by [`super::AgentRunState`].

use serde::{Deserialize, Serialize};

use super::super::model::{ModelRequest, PendingToolCall};

/// Durable step kinds for the Agent loop.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AgentStep {
    CallModel { request: ModelRequest },
    CallTools { calls: Vec<PendingToolCall> },
    AwaitApproval { calls: Vec<PendingToolCall> },
    Done { output: String },
    Failed { message: String },
    Cancelled,
}
