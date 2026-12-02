//! Tool approval decisions keyed by stable tool-call ID.

use crate::error::{AgentError, AgentResult};
use crate::tool::{ToolHandler, ToolRegistry};
use forge_contracts::agent::{
    ApprovalDecision, AgentRunState, AgentStep, PendingToolCall, ToolExecutionStatus, ToolSchema,
};
use forge_kernel::core::Cancellation;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolApprovalDecision {
    Approve,
    Reject,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolApproval {
    pub tool_call_id: String,
    pub decision: ToolApprovalDecision,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Executes pending tools under approval + ledger rules.
pub struct ApprovalExecutor {
    pub tools: ToolRegistry,
    pub executions: Arc<AtomicUsize>,
}

impl ApprovalExecutor {
    pub fn new(tools: ToolRegistry) -> Self {
        Self {
            tools,
            executions: Arc::new(AtomicUsize::new(0)),
        }
    }

    pub fn execution_count(&self) -> usize {
        self.executions.load(Ordering::SeqCst)
    }

    /// Apply one approval decision. Reject writes a tool-result string without executing.
    pub fn decide(
        state: &mut AgentRunState,
        approval: ToolApproval,
    ) -> AgentResult<()> {
        let decision = match approval.decision {
            ToolApprovalDecision::Approve => ApprovalDecision::Approved,
            ToolApprovalDecision::Reject => ApprovalDecision::Denied,
        };
        state
            .resolve_approval(&approval.tool_call_id, decision, approval.reason)
            .map_err(|e| AgentError::Message(e.to_string()))
    }

    /// After approvals, run (or skip) pending tools with ledger protection.
    pub async fn drain_tools(
        &self,
        state: &mut AgentRunState,
        principal: &crate::tool::AgentPrincipal,
        cancel: &Cancellation,
    ) -> AgentResult<Vec<(String, String)>> {
        if !matches!(state.next_step(), AgentStep::CallTools { .. }) {
            return Err(AgentError::Message("not awaiting tools".into()));
        }
        self.verify_tool_identity(state)?;

        let calls = state.pending_tool_calls.clone();
        let mut results = Vec::new();
        for call in &calls {
            let content = self
                .resolve_one(state, principal, cancel, call)
                .await?;
            results.push((call.id.clone(), content));
        }
        state
            .apply_tool_results(results.clone())
            .map_err(|e| AgentError::Message(e.to_string()))?;
        Ok(results)
    }

    async fn resolve_one(
        &self,
        state: &mut AgentRunState,
        principal: &crate::tool::AgentPrincipal,
        cancel: &Cancellation,
        call: &PendingToolCall,
    ) -> AgentResult<String> {
        if matches!(
            state.approval_state.decision(&call.id),
            Some(ApprovalDecision::Denied)
        ) {
            return Ok("denied by reviewer".into());
        }

        if let Some(rec) = state.tool_execution_ledger.get(&call.id) {
            match rec.status {
                ToolExecutionStatus::Succeeded => {
                    return Ok(rec
                        .result_or_error
                        .clone()
                        .unwrap_or(json!(null))
                        .to_string());
                }
                ToolExecutionStatus::InFlight => {
                    return Err(AgentError::Message(format!(
                        "tool {} still in-flight",
                        call.id
                    )));
                }
                ToolExecutionStatus::Unknown => {
                    let tool = self
                        .tools
                        .get(&call.name)
                        .ok_or_else(|| AgentError::UnknownTool(call.name.clone()))?;
                    if !tool.def.idempotent {
                        return Err(AgentError::Message(format!(
                            "non-idempotent tool {} requires recovery after Unknown",
                            call.name
                        )));
                    }
                    // Idempotent tools may retry after crash.
                }
                ToolExecutionStatus::Prepared | ToolExecutionStatus::Failed => {}
            }
        }

        state
            .tool_execution_ledger
            .mark_inflight(&call.id)
            .map_err(|e| AgentError::Message(e.to_string()))?;
        self.executions.fetch_add(1, Ordering::SeqCst);

        let output = self
            .tools
            .invoke(principal, cancel, &call.name, call.arguments.clone())
            .await
            .map(|(_, v)| v)?;

        state
            .tool_execution_ledger
            .mark_succeeded(&call.id, output.clone())
            .map_err(|e| AgentError::Message(e.to_string()))?;
        Ok(output.to_string())
    }

    fn verify_tool_identity(&self, state: &AgentRunState) -> AgentResult<()> {
        for call in &state.pending_tool_calls {
            let Some(registered) = state.tools.iter().find(|t| t.name == call.name) else {
                return Err(AgentError::Message(format!(
                    "tool identity missing: {}",
                    call.name
                )));
            };
            if registered.schema_hash != call.schema_hash {
                return Err(AgentError::Message(format!(
                    "tool schema drift: {} (expected {}, got {})",
                    call.name, call.schema_hash, registered.schema_hash
                )));
            }
            if self.tools.get(&call.name).is_none() {
                return Err(AgentError::UnknownTool(call.name.clone()));
            }
        }
        Ok(())
    }
}

/// Helper: mark crash recovery on a resumed state.
pub fn recover_after_crash(state: &mut AgentRunState) {
    state.tool_execution_ledger.recover_crash();
}

pub fn schema_for(def_name: &str, hash: &str) -> ToolSchema {
    ToolSchema {
        name: def_name.into(),
        description: def_name.into(),
        parameters: json!({"type": "object"}),
        schema_hash: hash.into(),
    }
}

/// Register a counting handler used by approval tests.
pub struct CountingTool {
    pub hits: Arc<AtomicUsize>,
}

impl ToolHandler for CountingTool {
    fn invoke<'a>(
        &'a self,
        _ctx: crate::tool::ToolContext<'a>,
    ) -> crate::tool::ToolFuture<'a> {
        let hits = self.hits.clone();
        Box::pin(async move {
            hits.fetch_add(1, Ordering::SeqCst);
            Ok(Value::String("executed".into()))
        })
    }
}
