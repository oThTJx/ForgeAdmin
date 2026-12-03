//! Ordered Agent stream events with duplicate suppression.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentStreamEvent {
    RunStarted {
        run_id: String,
    },
    TextDelta {
        run_id: String,
        seq: u64,
        text: String,
    },
    ToolCall {
        run_id: String,
        seq: u64,
        tool_call_id: String,
        name: String,
    },
    ToolResult {
        run_id: String,
        seq: u64,
        tool_call_id: String,
        output: Value,
    },
    ApprovalNeeded {
        run_id: String,
        seq: u64,
        tool_call_id: String,
    },
    RunFinished {
        run_id: String,
        seq: u64,
    },
    Cancelled {
        run_id: String,
        seq: u64,
    },
    Error {
        run_id: String,
        seq: u64,
        message: String,
    },
}

impl AgentStreamEvent {
    pub fn run_id(&self) -> &str {
        match self {
            Self::RunStarted { run_id }
            | Self::TextDelta { run_id, .. }
            | Self::ToolCall { run_id, .. }
            | Self::ToolResult { run_id, .. }
            | Self::ApprovalNeeded { run_id, .. }
            | Self::RunFinished { run_id, .. }
            | Self::Cancelled { run_id, .. }
            | Self::Error { run_id, .. } => run_id,
        }
    }

    pub fn seq(&self) -> Option<u64> {
        match self {
            Self::RunStarted { .. } => Some(0),
            Self::TextDelta { seq, .. }
            | Self::ToolCall { seq, .. }
            | Self::ToolResult { seq, .. }
            | Self::ApprovalNeeded { seq, .. }
            | Self::RunFinished { seq, .. }
            | Self::Cancelled { seq, .. }
            | Self::Error { seq, .. } => Some(*seq),
        }
    }

    pub fn dedupe_key(&self) -> String {
        match self {
            Self::RunStarted { run_id } => format!("{run_id}:start"),
            Self::TextDelta { run_id, seq, .. } => format!("{run_id}:text:{seq}"),
            Self::ToolCall {
                run_id,
                tool_call_id,
                ..
            } => format!("{run_id}:tool:{tool_call_id}"),
            Self::ToolResult {
                run_id,
                tool_call_id,
                ..
            } => format!("{run_id}:result:{tool_call_id}"),
            Self::ApprovalNeeded {
                run_id,
                tool_call_id,
                ..
            } => format!("{run_id}:approval:{tool_call_id}"),
            Self::RunFinished { run_id, .. } => format!("{run_id}:finish"),
            Self::Cancelled { run_id, .. } => format!("{run_id}:cancel"),
            Self::Error { run_id, seq, .. } => format!("{run_id}:error:{seq}"),
        }
    }
}

#[derive(Debug, Default)]
pub struct AgentStreamBuffer {
    events: Vec<AgentStreamEvent>,
    seen: HashSet<String>,
    cancelled: bool,
}

impl AgentStreamBuffer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, event: AgentStreamEvent) -> bool {
        if self.cancelled {
            return false;
        }
        if matches!(event, AgentStreamEvent::Cancelled { .. }) {
            self.cancelled = true;
        }
        let key = event.dedupe_key();
        if !self.seen.insert(key) {
            return false;
        }
        if let Some(seq) = event.seq() {
            if let Some(last) = self.events.last().and_then(|e| e.seq()) {
                if seq < last {
                    return false;
                }
            }
        }
        self.events.push(event);
        true
    }

    pub fn events(&self) -> &[AgentStreamEvent] {
        &self.events
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled
    }
}
