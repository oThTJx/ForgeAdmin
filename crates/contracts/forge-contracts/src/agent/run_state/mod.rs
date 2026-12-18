//! Versioned durable Agent run state.

mod approval;
mod store;
mod tool_ledger;

pub use approval::{ApprovalDecision, ApprovalEntry, ApprovalState};
pub use store::{
    AgentEffect, AgentRunClaim, AgentRunStore, AgentStreamEvent, EffectStatus, FencingToken,
    ModelAttempt, ModelAttemptStatus, ModelAttemptStore, PendingEffect, VersionedStoreFuture,
};
pub use tool_ledger::{ToolExecutionLedger, ToolExecutionRecord, ToolExecutionStatus};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use super::error::{AgentContractError, AgentContractResult};
use super::model::{
    AgentApprovalPolicy, AgentMessage, ModelRequest, ModelResponse, PendingToolCall, TokenUsage,
    ToolCallKey, ToolSchema,
};
use crate::canonical::canonical_json_sha256;
use crate::obs::TraceContext;

/// Persistent run-state format major version.
pub const AGENT_RUN_FORMAT: u32 = 2;

/// Default approval TTL when pausing for ConfirmByActor / IndependentReview.
pub const DEFAULT_APPROVAL_TTL_SECS: u64 = 15 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentRunStatus {
    Running,
    AwaitingModel,
    AwaitingTools,
    AwaitingApproval,
    OutcomeUnknown,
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
    /// Profile / turn system prompt; replayed on every model call and Recover.
    #[serde(default)]
    pub system: Option<String>,
    /// Count of prior conversation messages loaded into `messages` before the
    /// current user turn (so terminal persist can append only new messages).
    #[serde(default)]
    pub history_len: usize,
    /// Optimistic concurrency version for versioned stores.
    #[serde(default)]
    pub store_version: u64,
    /// Absolute unix deadline for the whole run (`None` = no deadline).
    #[serde(default)]
    pub run_deadline_unix: Option<u64>,
    /// Persisted count of tool results applied (survives driver restart).
    #[serde(default)]
    pub tool_calls_used: u32,
}

impl AgentRunState {
    pub fn new(
        run_id: impl Into<String>,
        conversation_id: impl Into<String>,
        input: impl Into<String>,
        tools: Vec<ToolSchema>,
    ) -> Self {
        Self::with_history(run_id, conversation_id, input, Vec::new(), tools)
            .expect("empty history is valid")
    }

    pub fn with_history(
        run_id: impl Into<String>,
        conversation_id: impl Into<String>,
        input: impl Into<String>,
        history: Vec<AgentMessage>,
        tools: Vec<ToolSchema>,
    ) -> AgentContractResult<Self> {
        Self::with_history_and_system(run_id, conversation_id, input, history, None, tools)
    }

    pub fn with_history_and_system(
        run_id: impl Into<String>,
        conversation_id: impl Into<String>,
        input: impl Into<String>,
        history: Vec<AgentMessage>,
        system: Option<String>,
        tools: Vec<ToolSchema>,
    ) -> AgentContractResult<Self> {
        for tool in &tools {
            if tool.name.trim().is_empty()
                || tool.description.trim().is_empty()
                || tool.fingerprint.schema_hash.trim().is_empty()
                || tool.fingerprint.policy_hash.trim().is_empty()
            {
                return Err(AgentContractError::Serde(
                    "ToolSchema requires name, description, and fingerprint hashes".into(),
                ));
            }
        }
        let input = input.into();
        let history_len = history.len();
        let mut messages = history;
        messages.push(AgentMessage::user(input.clone()));
        let mut state = Self {
            format_version: AGENT_RUN_FORMAT,
            run_id: run_id.into(),
            conversation_id: conversation_id.into(),
            status: AgentRunStatus::AwaitingModel,
            turn: 0,
            input,
            messages,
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
            system,
            history_len,
            store_version: 0,
            run_deadline_unix: None,
            tool_calls_used: 0,
        };
        state.queue_model_call();
        Ok(state)
    }

    /// Fail closed on unknown major format versions (including v1).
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
        let state: Self =
            serde_json::from_value(value).map_err(|e| AgentContractError::Serde(e.to_string()))?;
        state.validate_v2()?;
        Ok(state)
    }

    pub fn to_json(&self) -> AgentContractResult<Vec<u8>> {
        serde_json::to_vec(self).map_err(|e| AgentContractError::Serde(e.to_string()))
    }

    fn validate_v2(&self) -> AgentContractResult<()> {
        if self.format_version != AGENT_RUN_FORMAT {
            return Err(AgentContractError::UnknownFormatVersion(
                self.format_version,
            ));
        }
        for msg in &self.messages {
            if msg.role == super::model::AgentRole::Assistant && !msg.tool_calls.is_empty() {
                for call in &msg.tool_calls {
                    if call.provider_call_id.trim().is_empty()
                        || call.schema_hash.trim().is_empty()
                        || call.tool_call_key.as_str().is_empty()
                    {
                        return Err(AgentContractError::Serde(
                            "assistant tool_calls require key, provider id, and schema_hash".into(),
                        ));
                    }
                }
            }
        }
        for tool in &self.tools {
            if tool.fingerprint.schema_hash.is_empty() || tool.fingerprint.policy_hash.is_empty() {
                return Err(AgentContractError::Serde(
                    "ToolSchema fingerprint incomplete".into(),
                ));
            }
        }
        Ok(())
    }

    fn queue_model_call(&mut self) {
        let request = ModelRequest {
            run_id: self.run_id.clone(),
            turn: self.turn.saturating_add(1),
            system: self.system.clone(),
            messages: self.messages.clone(),
            tools: self.tools.clone(),
            metadata: self.model_call_metadata(),
        };
        self.pending_model_call = Some(request);
        self.status = AgentRunStatus::AwaitingModel;
    }

    /// Scalar execution context copied into the next model call.
    pub fn model_call_metadata(&self) -> Value {
        let mut out = serde_json::Map::new();
        for key in [
            "tenant_id",
            "tenant_product_id",
            "actor_id",
            "deadline_unix_ms",
            "request_id",
            "trace_id",
            "idempotency_key",
        ] {
            if let Some(value) = self.metadata.get(key) {
                out.insert(key.to_string(), value.clone());
            }
        }
        Value::Object(out)
    }

    pub fn pending_approval_calls(&self) -> Vec<PendingToolCall> {
        self.pending_tool_calls
            .iter()
            .filter(|c| {
                c.requires_approval()
                    && matches!(
                        self.approval_state.decision(c.tool_call_key.as_str()),
                        None | Some(ApprovalDecision::Pending)
                    )
            })
            .cloned()
            .collect()
    }

    /// Calls the driver may invoke now (skips ledger-Succeeded; stops before
    /// undecided approval-required calls).
    pub fn executable_prefix(&self) -> Vec<PendingToolCall> {
        self.tool_batch_prefix(false)
    }

    /// Calls that may be written into history now, including ledger-Succeeded
    /// entries still waiting to be appended as tool messages.
    pub fn feedable_prefix(&self) -> Vec<PendingToolCall> {
        self.tool_batch_prefix(true)
    }

    fn tool_batch_prefix(&self, include_succeeded: bool) -> Vec<PendingToolCall> {
        let mut out = Vec::new();
        for call in &self.pending_tool_calls {
            let key = call.tool_call_key.as_str();
            let succeeded = self.tool_execution_ledger.get(key).is_some_and(|r| {
                matches!(
                    r.status,
                    ToolExecutionStatus::Succeeded | ToolExecutionStatus::Reconciled
                )
            });
            if succeeded && !include_succeeded {
                continue;
            }
            if call.requires_approval() {
                match self.approval_state.decision(key) {
                    Some(ApprovalDecision::Approved) => out.push(call.clone()),
                    Some(ApprovalDecision::Denied) => {
                        out.push(call.clone());
                        break;
                    }
                    Some(ApprovalDecision::Pending) | None => {
                        if succeeded && include_succeeded {
                            out.push(call.clone());
                            continue;
                        }
                        break;
                    }
                }
            } else {
                out.push(call.clone());
            }
        }
        out
    }

    pub fn apply_model_response(&mut self, response: ModelResponse) -> AgentContractResult<()> {
        if self.status != AgentRunStatus::AwaitingModel {
            return Err(AgentContractError::InvalidTransition(format!(
                "model response while {:?}",
                self.status
            )));
        }
        if self.pending_model_call.is_none() {
            return Err(AgentContractError::InvalidTransition(
                "no pending model call".into(),
            ));
        }
        self.pending_model_call = None;
        self.turn = self.turn.saturating_add(1);
        self.usage = self.usage.saturating_add(response.usage);
        if let Some(invocation_id) = response
            .raw
            .as_ref()
            .and_then(|v| v.get("invocation_id"))
            .and_then(|v| v.as_str())
            .filter(|id| !id.trim().is_empty())
        {
            self.metadata.insert(
                "last_invocation_id".into(),
                serde_json::Value::String(invocation_id.to_string()),
            );
        }

        let mut tool_calls = response.tool_calls;
        for call in &mut tool_calls {
            if call.provider_call_id.trim().is_empty() {
                return Err(AgentContractError::InvalidTransition(
                    "provider_call_id is required".into(),
                ));
            }
            if call.tool_call_key.as_str().is_empty() {
                call.tool_call_key = ToolCallKey::new(self.turn, &call.provider_call_id);
            }
            let tool = self
                .tools
                .iter()
                .find(|t| t.name == call.name)
                .ok_or_else(|| {
                    AgentContractError::InvalidTransition(format!("unknown tool {}", call.name))
                })?;
            if call.schema_hash != tool.fingerprint.schema_hash {
                return Err(AgentContractError::InvalidTransition(format!(
                    "schema_hash drift for {}",
                    call.name
                )));
            }
            if call.origin != tool.fingerprint.origin {
                return Err(AgentContractError::InvalidTransition(format!(
                    "origin drift for {}",
                    call.name
                )));
            }
            if call.approval != tool.approval {
                call.approval = tool.approval;
            }
        }

        let assistant_msg = if response.message.tool_calls.is_empty() && !tool_calls.is_empty() {
            AgentMessage::assistant_with_calls(response.message.content, tool_calls.clone())
        } else {
            let mut msg = response.message;
            if msg.tool_calls.is_empty() {
                msg.tool_calls = tool_calls.clone();
            }
            msg
        };
        self.messages.push(assistant_msg);

        if tool_calls.is_empty() {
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

        self.pending_tool_calls = tool_calls;
        self.open_approvals_for_pending()?;
        self.recompute_tool_status()?;
        Ok(())
    }

    fn now_unix() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    fn open_approvals_for_pending(&mut self) -> AgentContractResult<()> {
        let now = Self::now_unix();
        for call in &self.pending_tool_calls {
            if !call.requires_approval() {
                continue;
            }
            if self
                .approval_state
                .decision(call.tool_call_key.as_str())
                .is_none()
            {
                let tool = self.tools.iter().find(|t| t.name == call.name);
                self.approval_state.set(ApprovalEntry {
                    tool_call_key: call.tool_call_key.clone(),
                    decision: ApprovalDecision::Pending,
                    reason: None,
                    requested_at_unix: now,
                    expires_at_unix: now.saturating_add(DEFAULT_APPROVAL_TTL_SECS),
                    decided_by_user_id: None,
                    schema_hash: call.schema_hash.clone(),
                    policy_hash: tool
                        .map(|t| t.fingerprint.policy_hash.clone())
                        .unwrap_or_default(),
                    arguments_hash: arguments_hash(&call.arguments),
                    origin: serde_json::to_string(&call.origin).unwrap_or_default(),
                    decided_at_unix: None,
                });
            }
        }
        Ok(())
    }

    fn recompute_tool_status(&mut self) -> AgentContractResult<()> {
        if self.pending_tool_calls.is_empty() {
            self.queue_model_call();
            return Ok(());
        }
        // Pause at first undecided approval-required call; earlier calls may run.
        for call in &self.pending_tool_calls {
            let key = call.tool_call_key.as_str();
            if self
                .tool_execution_ledger
                .get(key)
                .is_some_and(|r| r.status == ToolExecutionStatus::Succeeded)
            {
                continue;
            }
            if call.requires_approval() {
                match self.approval_state.decision(key) {
                    Some(ApprovalDecision::Approved) => {
                        let tool_call_key = call.tool_call_key.clone();
                        self.prepare_ledger_for_keys(std::slice::from_ref(&tool_call_key))?;
                        self.status = AgentRunStatus::AwaitingTools;
                        return Ok(());
                    }
                    Some(ApprovalDecision::Denied) => {
                        // Denial handled when applying tool results / denial text.
                        self.status = AgentRunStatus::AwaitingTools;
                        return Ok(());
                    }
                    Some(ApprovalDecision::Pending) | None => {
                        self.status = AgentRunStatus::AwaitingApproval;
                        return Ok(());
                    }
                }
            } else {
                self.prepare_ledger_for_keys(
                    &self
                        .executable_prefix()
                        .into_iter()
                        .map(|c| c.tool_call_key)
                        .collect::<Vec<_>>(),
                )?;
                self.status = AgentRunStatus::AwaitingTools;
                return Ok(());
            }
        }
        // All succeeded already.
        self.pending_tool_calls.clear();
        self.queue_model_call();
        Ok(())
    }

    fn prepare_ledger_for_keys(&mut self, keys: &[ToolCallKey]) -> AgentContractResult<()> {
        for key in keys {
            let call = self
                .pending_tool_calls
                .iter()
                .find(|c| c.tool_call_key == *key)
                .ok_or_else(|| {
                    AgentContractError::InvalidTransition(format!("missing pending {}", key))
                })?;
            if self.tool_execution_ledger.get(key.as_str()).is_none() {
                let hash = arguments_hash(&call.arguments);
                self.tool_execution_ledger
                    .prepare(key.as_str(), &call.name, hash)?;
            }
        }
        Ok(())
    }

    pub fn resolve_approval(
        &mut self,
        tool_call_key: &str,
        decision: ApprovalDecision,
        reason: Option<String>,
        decided_by_user_id: Option<String>,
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
        let call = self
            .pending_tool_calls
            .iter()
            .find(|c| c.tool_call_key.as_str() == tool_call_key)
            .cloned()
            .ok_or_else(|| {
                AgentContractError::InvalidTransition(format!("unknown tool call {tool_call_key}"))
            })?;

        if matches!(call.approval, AgentApprovalPolicy::IndependentReview) {
            if let Some(ref actor) = decided_by_user_id {
                if self.metadata.get("actor_user_id").and_then(|v| v.as_str())
                    == Some(actor.as_str())
                {
                    return Err(AgentContractError::InvalidTransition(
                        "destructive tools cannot be self-approved by the run owner".into(),
                    ));
                }
            }
        }

        let now = Self::now_unix();
        let mut entry =
            self.approval_state
                .entry(tool_call_key)
                .cloned()
                .unwrap_or(ApprovalEntry {
                    tool_call_key: call.tool_call_key.clone(),
                    decision: ApprovalDecision::Pending,
                    reason: None,
                    requested_at_unix: now,
                    expires_at_unix: now.saturating_add(DEFAULT_APPROVAL_TTL_SECS),
                    decided_by_user_id: None,
                    schema_hash: call.schema_hash.clone(),
                    policy_hash: String::new(),
                    arguments_hash: arguments_hash(&call.arguments),
                    origin: serde_json::to_string(&call.origin).unwrap_or_default(),
                    decided_at_unix: None,
                });
        if entry.expires_at_unix < now {
            return Err(AgentContractError::InvalidTransition(
                "approval expired".into(),
            ));
        }
        // Rows persisted before the contract hash was frozen get it at decision time.
        if entry.schema_hash.is_empty() {
            entry.schema_hash = call.schema_hash.clone();
        }
        if entry.arguments_hash.is_empty() {
            entry.arguments_hash = arguments_hash(&call.arguments);
        }
        entry.decision = decision;
        entry.reason = reason;
        entry.decided_by_user_id = decided_by_user_id;
        entry.decided_at_unix = Some(now);
        self.approval_state.set(entry);
        self.recompute_tool_status()?;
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
        let feedable = self.feedable_prefix();
        if results.is_empty() || results.len() > feedable.len() {
            return Err(AgentContractError::InvalidTransition(
                "tool result count mismatch for feedable prefix".into(),
            ));
        }
        // Allow a non-empty prefix so the outbox can commit one ExecuteTool at a time.
        for (i, (key, content)) in results.iter().enumerate() {
            let call = feedable.get(i).ok_or_else(|| {
                AgentContractError::InvalidTransition(format!("unknown tool result {key}"))
            })?;
            if call.tool_call_key.as_str() != key {
                return Err(AgentContractError::InvalidTransition(format!(
                    "tool result order mismatch: expected {}, got {key}",
                    call.tool_call_key
                )));
            }
            self.messages.push(AgentMessage::tool(
                call.provider_call_id.clone(),
                call.name.clone(),
                content,
            ));
            self.tool_calls_used = self.tool_calls_used.saturating_add(1);
        }

        let done_keys: BTreeMap<String, ()> =
            results.iter().map(|(k, _)| (k.clone(), ())).collect();
        self.pending_tool_calls
            .retain(|c| !done_keys.contains_key(c.tool_call_key.as_str()));

        if self.pending_tool_calls.is_empty() {
            self.queue_model_call();
        } else {
            self.recompute_tool_status()?;
        }
        Ok(())
    }

    /// Apply a single outbox tool result (must be the next feedable call).
    pub fn apply_one_tool_result(
        &mut self,
        tool_call_key: &str,
        content: impl Into<String>,
    ) -> AgentContractResult<()> {
        self.apply_tool_results(vec![(tool_call_key.to_string(), content.into())])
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

    /// Detect resume drift when catalog tool origin/schema/policy changed.
    pub fn assert_tool_catalog_compatible(
        &self,
        catalog: &[ToolSchema],
    ) -> AgentContractResult<()> {
        for pending in &self.pending_tool_calls {
            let current = catalog
                .iter()
                .find(|t| t.name == pending.name)
                .ok_or_else(|| {
                    AgentContractError::InvalidTransition(format!(
                        "tool {} missing from catalog on resume",
                        pending.name
                    ))
                })?;
            if current.fingerprint.origin != pending.origin {
                return Err(AgentContractError::InvalidTransition(format!(
                    "origin/version drift for {}",
                    pending.name
                )));
            }
            if current.fingerprint.schema_hash != pending.schema_hash {
                return Err(AgentContractError::InvalidTransition(format!(
                    "schema fingerprint drift for {}",
                    pending.name
                )));
            }
            if let Some(frozen) = self.tools.iter().find(|t| t.name == pending.name) {
                if frozen.fingerprint.policy_hash != current.fingerprint.policy_hash {
                    return Err(AgentContractError::InvalidTransition(format!(
                        "policy fingerprint drift for {}",
                        pending.name
                    )));
                }
            }
        }
        Ok(())
    }
}

fn arguments_hash(value: &Value) -> String {
    canonical_json_sha256(value)
}
