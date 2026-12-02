//! Versioned durable Agent run state.

mod approval;
mod step;
mod store;
mod tool_ledger;

pub use approval::{ApprovalDecision, ApprovalEntry, ApprovalState};
pub use step::AgentStep;
pub use store::{AgentRunStore, AgentStoreFuture};
pub use tool_ledger::{ToolExecutionLedger, ToolExecutionRecord, ToolExecutionStatus};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

use super::error::{AgentContractError, AgentContractResult};
use super::model::{AgentMessage, ModelRequest, ModelResponse, PendingToolCall, TokenUsage, ToolSchema};
use crate::obs::TraceContext;

/// Persistent run-state format major version.
pub const AGENT_RUN_FORMAT: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentRunStatus {
    Running,
    AwaitingModel,
    AwaitingTools,
    AwaitingApproval,
    Done,
    Failed,
    Cancelled,
}

/// Serializable Agent run envelope (no provider objects).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentRunState {
    pub format_version: u32,
    pub run_id: String,
    pub conversation_id: String,
    pub status: AgentRunStatus,
    pub turn: u32,
    pub input: String,
    pub messages: Vec<AgentMessage>,
    pub usage: TokenUsage,
    #[serde(default)]
    pub deadline: Option<String>,
    #[serde(default)]
    pub pending_model_call: Option<ModelRequest>,
    #[serde(default)]
    pub pending_tool_calls: Vec<PendingToolCall>,
    #[serde(default)]
    pub approval_state: ApprovalState,
    #[serde(default)]
    pub tool_execution_ledger: ToolExecutionLedger,
    #[serde(default)]
    pub guardrail_results: Vec<Value>,
    pub trace_context: TraceContext,
    #[serde(default)]
    pub metadata: BTreeMap<String, Value>,
    #[serde(default)]
    pub tools: Vec<ToolSchema>,
    #[serde(default)]
    pub last_output: Option<String>,
    #[serde(default)]
    pub failure_message: Option<String>,
}

impl AgentRunState {
    pub fn new(
        run_id: impl Into<String>,
        conversation_id: impl Into<String>,
        input: impl Into<String>,
        tools: Vec<ToolSchema>,
    ) -> Self {
        let input = input.into();
        let mut state = Self {
            format_version: AGENT_RUN_FORMAT,
            run_id: run_id.into(),
            conversation_id: conversation_id.into(),
            status: AgentRunStatus::AwaitingModel,
            turn: 0,
            input: input.clone(),
            messages: vec![AgentMessage::user(input)],
            usage: TokenUsage::default(),
            deadline: None,
            pending_model_call: None,
            pending_tool_calls: Vec::new(),
            approval_state: ApprovalState::default(),
            tool_execution_ledger: ToolExecutionLedger::default(),
            guardrail_results: Vec::new(),
            trace_context: TraceContext::new_root(),
            metadata: BTreeMap::new(),
            tools,
            last_output: None,
            failure_message: None,
        };
        state.queue_model_call();
        state
    }

    /// Fail closed on unknown major format versions.
    pub fn from_json(bytes: &[u8]) -> AgentContractResult<Self> {
        let value: Value =
            serde_json::from_slice(bytes).map_err(|e| AgentContractError::Serde(e.to_string()))?;
        let version = value
            .get("format_version")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| AgentContractError::Serde("missing format_version".into()))?;
        if version != u64::from(AGENT_RUN_FORMAT) {
            return Err(AgentContractError::UnknownFormatVersion(version as u32));
        }
        serde_json::from_value(value).map_err(|e| AgentContractError::Serde(e.to_string()))
    }

    pub fn to_json(&self) -> AgentContractResult<Vec<u8>> {
        serde_json::to_vec(self).map_err(|e| AgentContractError::Serde(e.to_string()))
    }

    fn queue_model_call(&mut self) {
        let request = ModelRequest {
            run_id: self.run_id.clone(),
            turn: self.turn.saturating_add(1),
            system: None,
            messages: self.messages.clone(),
            tools: self.tools.clone(),
            metadata: json!({}),
        };
        self.pending_model_call = Some(request);
        self.status = AgentRunStatus::AwaitingModel;
    }

    /// Emit the next step. Re-emits a pending model call without consuming a turn.
    pub fn next_step(&self) -> AgentStep {
        match self.status {
            AgentRunStatus::AwaitingModel => {
                let request = self
                    .pending_model_call
                    .clone()
                    .unwrap_or_else(|| ModelRequest {
                        run_id: self.run_id.clone(),
                        turn: self.turn.saturating_add(1),
                        system: None,
                        messages: self.messages.clone(),
                        tools: self.tools.clone(),
                        metadata: json!({}),
                    });
                AgentStep::CallModel { request }
            }
            AgentRunStatus::AwaitingApproval => AgentStep::AwaitApproval {
                calls: self.pending_tool_calls.clone(),
            },
            AgentRunStatus::AwaitingTools => AgentStep::CallTools {
                calls: self.pending_tool_calls.clone(),
            },
            AgentRunStatus::Done => AgentStep::Done {
                output: self.last_output.clone().unwrap_or_default(),
            },
            AgentRunStatus::Failed => AgentStep::Failed {
                message: self
                    .failure_message
                    .clone()
                    .unwrap_or_else(|| "failed".into()),
            },
            AgentRunStatus::Cancelled => AgentStep::Cancelled,
            AgentRunStatus::Running => AgentStep::Failed {
                message: "invalid running status without pending work".into(),
            },
        }
    }

    pub fn apply_model_response(&mut self, response: ModelResponse) -> AgentContractResult<()> {
        if self.status != AgentRunStatus::AwaitingModel {
            return Err(AgentContractError::InvalidTransition(format!(
                "model response while {:?}",
                self.status
            )));
        }
        // Consuming the pending call advances the turn exactly once.
        if self.pending_model_call.is_none() {
            return Err(AgentContractError::InvalidTransition(
                "no pending model call".into(),
            ));
        }
        self.pending_model_call = None;
        self.turn = self.turn.saturating_add(1);
        self.usage = self.usage.saturating_add(response.usage);
        self.messages.push(response.message);

        if response.tool_calls.is_empty() {
            self.last_output = Some(
                self.messages
                    .last()
                    .map(|m| m.content.clone())
                    .unwrap_or_default(),
            );
            self.pending_tool_calls.clear();
            self.status = AgentRunStatus::Done;
            return Ok(());
        }

        self.pending_tool_calls = response.tool_calls;
        let needs_approval = self
            .pending_tool_calls
            .iter()
            .any(|c| c.requires_approval);
        if needs_approval {
            for call in &self.pending_tool_calls {
                if call.requires_approval
                    && self.approval_state.decision(&call.id).is_none()
                {
                    self.approval_state.set(ApprovalEntry {
                        tool_call_id: call.id.clone(),
                        decision: ApprovalDecision::Pending,
                        reason: None,
                    });
                }
            }
            self.status = AgentRunStatus::AwaitingApproval;
        } else {
            self.prepare_ledger_for_pending()?;
            self.status = AgentRunStatus::AwaitingTools;
        }
        Ok(())
    }

    fn prepare_ledger_for_pending(&mut self) -> AgentContractResult<()> {
        for call in &self.pending_tool_calls {
            if self.tool_execution_ledger.get(&call.id).is_none() {
                let hash = arguments_hash(&call.arguments);
                self.tool_execution_ledger
                    .prepare(&call.id, &call.name, hash)?;
            }
        }
        Ok(())
    }

    pub fn resolve_approval(
        &mut self,
        tool_call_id: &str,
        decision: ApprovalDecision,
        reason: Option<String>,
    ) -> AgentContractResult<()> {
        if self.status != AgentRunStatus::AwaitingApproval {
            return Err(AgentContractError::InvalidTransition(format!(
                "approval while {:?}",
                self.status
            )));
        }
        if decision == ApprovalDecision::Pending {
            return Err(AgentContractError::InvalidTransition(
                "approval must be approved or denied".into(),
            ));
        }
        if !self.pending_tool_calls.iter().any(|c| c.id == tool_call_id) {
            return Err(AgentContractError::InvalidTransition(format!(
                "unknown tool call {tool_call_id}"
            )));
        }
        self.approval_state.set(ApprovalEntry {
            tool_call_id: tool_call_id.to_string(),
            decision,
            reason,
        });
        if self.approval_state.all_resolved()
            || self
                .pending_tool_calls
                .iter()
                .filter(|c| c.requires_approval)
                .all(|c| {
                    matches!(
                        self.approval_state.decision(&c.id),
                        Some(ApprovalDecision::Approved | ApprovalDecision::Denied)
                    )
                })
        {
            // Denied calls stay in pending list; driver answers with denial text.
            self.prepare_ledger_for_pending()?;
            self.status = AgentRunStatus::AwaitingTools;
        }
        Ok(())
    }

    pub fn apply_tool_results(
        &mut self,
        results: Vec<(String, String)>,
    ) -> AgentContractResult<()> {
        if self.status != AgentRunStatus::AwaitingTools {
            return Err(AgentContractError::InvalidTransition(format!(
                "tool results while {:?}",
                self.status
            )));
        }
        if results.len() != self.pending_tool_calls.len() {
            return Err(AgentContractError::InvalidTransition(
                "tool result count mismatch".into(),
            ));
        }
        for (id, content) in &results {
            let call = self
                .pending_tool_calls
                .iter()
                .find(|c| c.id == *id)
                .ok_or_else(|| {
                    AgentContractError::InvalidTransition(format!("unknown tool result {id}"))
                })?;
            // Feeding cached Succeeded results into history is allowed; the
            // ledger refuses a second mark_inflight / mark_succeeded.
            self.messages
                .push(AgentMessage::tool(id, call.name.clone(), content));
        }
        self.pending_tool_calls.clear();
        self.queue_model_call();
        Ok(())
    }

    pub fn cancel(&mut self) {
        self.status = AgentRunStatus::Cancelled;
        self.pending_model_call = None;
        self.pending_tool_calls.clear();
    }

    pub fn fail(&mut self, message: impl Into<String>) {
        self.failure_message = Some(message.into());
        self.status = AgentRunStatus::Failed;
        self.pending_model_call = None;
        self.pending_tool_calls.clear();
    }
}

fn arguments_hash(value: &Value) -> String {
    // Stable enough for spike/tests; Task 8+ may switch to sha256.
    let raw = serde_json::to_string(value).unwrap_or_default();
    format!("{:016x}", fnv1a64(raw.as_bytes()))
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in bytes {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}
