//! Rig Agent adapter (Plan 05).
//!
//! Default builds do **not** depend on `rig-core` (Rig's MSRV is ahead of
//! Forge's 1.85 workspace). The adapter implements the wrap-rig-with-ledger
//! path: Rig-shaped run DTOs + Forge `AgentRunState` / tool ledger.
//!
//! Unstable Rig types are not re-exported.

mod adapter;
mod fit;
mod mapping;
mod model;
mod tool;

pub use adapter::{ledger_status, RigAgentAdapter, ToolFn};
pub use fit::{evaluate_rig_fit, FitDecision, RigCapability, RigFitReport};
pub use mapping::{
    RigAgentRun, RigEntry, RigMessage, RigRunMapping, RigRunStatus, RigToolCall,
};
pub use model::RigModelGateway;
pub use tool::RigToolBridge;

/// Backward-compatible aliases for the Task 5 fit spike.
pub type SpikeAgentRun = RigAgentRun;
pub type SpikeMessage = RigMessage;
pub type SpikeToolCall = RigToolCall;
pub type SpikeEntry = RigEntry;
pub type SpikeRunStatus = RigRunStatus;

/// Spike step enum kept for `tests/fit.rs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpikeStep {
    CallModel { turn: u32 },
    CallTools { calls: Vec<RigToolCall> },
    Done,
    Cancelled,
}

impl RigAgentRun {
    pub const FORMAT: u32 = RigRunMapping::RIG_FORMAT;

    pub fn new(prompt: impl Into<String>) -> Self {
        Self {
            format_version: Self::FORMAT,
            run_id: "spike".into(),
            prompt: prompt.into(),
            turn: 0,
            max_turns: 8,
            history: Vec::new(),
            pending_tool_calls: Vec::new(),
            status: RigRunStatus::ReadyForModel,
            usage_tokens: 0,
            cancelled: false,
            tools: Vec::new(),
            entries: Vec::new(),
        }
    }

    pub fn next_step(&self) -> SpikeStep {
        if self.cancelled {
            return SpikeStep::Cancelled;
        }
        match self.status {
            RigRunStatus::ReadyForModel => SpikeStep::CallModel {
                turn: self.turn + 1,
            },
            RigRunStatus::AwaitingTools | RigRunStatus::AwaitingApproval => SpikeStep::CallTools {
                calls: self.pending_tool_calls.clone(),
            },
            RigRunStatus::Done | RigRunStatus::Failed => SpikeStep::Done,
            RigRunStatus::Cancelled => SpikeStep::Cancelled,
        }
    }

    pub fn model_response(
        &mut self,
        assistant: impl Into<String>,
        tool_calls: Vec<RigToolCall>,
        usage_tokens: u64,
    ) -> Result<(), String> {
        if self.status != RigRunStatus::ReadyForModel {
            return Err("out_of_order_model_response".into());
        }
        self.turn += 1;
        if self.turn > self.max_turns {
            return Err("max_turns".into());
        }
        self.usage_tokens = self.usage_tokens.saturating_add(usage_tokens);
        self.history.push(RigMessage {
            role: "assistant".into(),
            content: assistant.into(),
            name: None,
            tool_call_id: None,
        });
        if tool_calls.is_empty() {
            self.status = RigRunStatus::Done;
            self.pending_tool_calls.clear();
        } else {
            self.pending_tool_calls = tool_calls;
            self.status = RigRunStatus::AwaitingTools;
        }
        Ok(())
    }

    pub fn tool_results(&mut self, results: Vec<(String, String)>) -> Result<(), String> {
        if self.status != RigRunStatus::AwaitingTools
            && self.status != RigRunStatus::AwaitingApproval
        {
            return Err("out_of_order_tool_results".into());
        }
        if results.len() != self.pending_tool_calls.len() {
            return Err("tool_result_count_mismatch".into());
        }
        for (id, content) in results {
            if !self.pending_tool_calls.iter().any(|c| c.id == id) {
                return Err(format!("unknown_tool_call:{id}"));
            }
            self.history.push(RigMessage {
                role: "tool".into(),
                content,
                name: None,
                tool_call_id: Some(id),
            });
        }
        self.pending_tool_calls.clear();
        self.status = RigRunStatus::ReadyForModel;
        Ok(())
    }

    pub fn cancel(&mut self) {
        self.cancelled = true;
        self.status = RigRunStatus::Cancelled;
    }

    pub fn append_entry(&mut self, kind: impl Into<String>, value: serde_json::Value) {
        self.entries.push(RigEntry {
            kind: kind.into(),
            turn: self.turn,
            value,
        });
    }

    pub fn round_trip_json(&self) -> Result<Self, String> {
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        let restored: Self = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        if restored.format_version != Self::FORMAT {
            return Err("format_version_mismatch".into());
        }
        Ok(restored)
    }
}
