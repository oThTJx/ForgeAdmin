//! Wrap-Rig-with-ledger Agent adapter.

use crate::mapping::RigRunMapping;
use crate::model::RigModelGateway;
use crate::tool::RigToolBridge;
use forge_agent::{
    AgentContractError, AgentContractResult, AgentRunState, AgentRunStatus, AgentRunStore,
    AgentStep, AgentStreamBuffer, AgentStreamEvent, ApprovalDecision, ModelGateway,
    PendingToolCall, ToolExecutionStatus, ToolSchema,
};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;

/// Host tool handler invoked after ledger `InFlight` claim.
pub type ToolFn = Arc<dyn Fn(&PendingToolCall) -> String + Send + Sync>;

/// Rig-driven Agent loop with Forge-owned ledger and tool identity checks.
pub struct RigAgentAdapter {
    model: Arc<RigModelGateway>,
    tools: RigToolBridge,
    handlers: HashMap<String, ToolFn>,
    stream: AgentStreamBuffer,
    seq: u64,
}

impl RigAgentAdapter {
    pub fn new(model: Arc<RigModelGateway>) -> Self {
        Self {
            model,
            tools: RigToolBridge::default(),
            handlers: HashMap::new(),
            stream: AgentStreamBuffer::new(),
            seq: 0,
        }
    }

    pub fn register_tool(&mut self, name: impl Into<String>, handler: ToolFn) {
        self.handlers.insert(name.into(), handler);
    }

    pub fn stream_events(&self) -> &[AgentStreamEvent] {
        self.stream.events()
    }

    pub fn tool_bridge(&self) -> &RigToolBridge {
        &self.tools
    }

    pub fn start(
        &mut self,
        run_id: impl Into<String>,
        conversation_id: impl Into<String>,
        input: impl Into<String>,
        advertised_tools: Vec<ToolSchema>,
    ) -> AgentRunState {
        self.tools.record_advertised(&advertised_tools);
        let state = AgentRunState::new(run_id, conversation_id, input, advertised_tools);
        self.emit(AgentStreamEvent::RunStarted {
            run_id: state.run_id.clone(),
        });
        state
    }

    pub async fn resume<S: AgentRunStore>(
        &mut self,
        store: &S,
        run_id: &str,
        rebuilt_tools: &[ToolSchema],
    ) -> AgentContractResult<AgentRunState> {
        let mut state = store
            .load(run_id)
            .await?
            .ok_or_else(|| AgentContractError::Message(format!("run not found: {run_id}")))?;
        self.tools.validate_resume(&state, rebuilt_tools)?;
        // Keep durable tool list in sync with the rebuilt set after validation.
        state.tools = rebuilt_tools.to_vec();
        Ok(state)
    }

    pub async fn drive_until_pause_or_done<S: AgentRunStore>(
        &mut self,
        store: &S,
        state: &mut AgentRunState,
    ) -> AgentContractResult<AgentStep> {
        loop {
            let step = state.next_step();
            match step {
                AgentStep::CallModel { ref request } => {
                    let response = self.model.complete(request).await?;
                    if !response.message.content.is_empty() {
                        self.seq += 1;
                        self.emit(AgentStreamEvent::TextDelta {
                            run_id: state.run_id.clone(),
                            seq: self.seq,
                            text: response.message.content.clone(),
                        });
                    }
                    for call in &response.tool_calls {
                        self.seq += 1;
                        self.emit(AgentStreamEvent::ToolCall {
                            run_id: state.run_id.clone(),
                            seq: self.seq,
                            tool_call_id: call.id.clone(),
                            name: call.name.clone(),
                        });
                    }
                    state.apply_model_response(response)?;
                    self.tools.validate_pending(&state.pending_tool_calls)?;
                    store.save(state).await?;
                    if matches!(
                        state.status,
                        AgentRunStatus::AwaitingApproval | AgentRunStatus::Done
                    ) {
                        if state.status == AgentRunStatus::AwaitingApproval {
                            for call in &state.pending_tool_calls {
                                if call.requires_approval {
                                    self.seq += 1;
                                    self.emit(AgentStreamEvent::ApprovalNeeded {
                                        run_id: state.run_id.clone(),
                                        seq: self.seq,
                                        tool_call_id: call.id.clone(),
                                    });
                                }
                            }
                        }
                        if state.status == AgentRunStatus::Done {
                            self.finish(state);
                        }
                        return Ok(state.next_step());
                    }
                }
                AgentStep::AwaitApproval { .. } => {
                    store.save(state).await?;
                    return Ok(step);
                }
                AgentStep::CallTools { calls } => {
                    self.tools.validate_pending(&calls)?;
                    let mut results = Vec::new();
                    for call in &calls {
                        let denied = matches!(
                            state.approval_state.decision(&call.id),
                            Some(ApprovalDecision::Denied)
                        );
                        if denied {
                            let (id, content) = RigToolBridge::answer_denied(call);
                            results.push((id, content));
                            continue;
                        }
                        state.tool_execution_ledger.mark_inflight(&call.id)?;
                        store.save(state).await?;
                        let output = match self.handlers.get(&call.name) {
                            Some(handler) => handler(call),
                            None => {
                                state
                                    .tool_execution_ledger
                                    .mark_failed(&call.id, "handler_missing")?;
                                store.save(state).await?;
                                return Err(AgentContractError::Message(format!(
                                    "missing tool handler `{}`",
                                    call.name
                                )));
                            }
                        };
                        state
                            .tool_execution_ledger
                            .mark_succeeded(&call.id, json!(&output))?;
                        self.seq += 1;
                        self.emit(AgentStreamEvent::ToolResult {
                            run_id: state.run_id.clone(),
                            seq: self.seq,
                            tool_call_id: call.id.clone(),
                            output: json!(&output),
                        });
                        results.push((call.id.clone(), output));
                    }
                    state.apply_tool_results(results)?;
                    store.save(state).await?;
                }
                AgentStep::Done { .. } => {
                    self.finish(state);
                    store.save(state).await?;
                    return Ok(step);
                }
                AgentStep::Failed { .. } | AgentStep::Cancelled => {
                    store.save(state).await?;
                    return Ok(step);
                }
            }
        }
    }

    pub async fn approve_and_continue<S: AgentRunStore>(
        &mut self,
        store: &S,
        state: &mut AgentRunState,
        tool_call_id: &str,
        decision: ApprovalDecision,
    ) -> AgentContractResult<AgentStep> {
        state.resolve_approval(tool_call_id, decision, None)?;
        store.save(state).await?;
        self.drive_until_pause_or_done(store, state).await
    }

    pub fn to_rig_run(&self, state: &AgentRunState) -> crate::mapping::RigAgentRun {
        RigRunMapping::from_forge(state)
    }

    fn finish(&mut self, state: &AgentRunState) {
        self.seq += 1;
        self.emit(AgentStreamEvent::RunFinished {
            run_id: state.run_id.clone(),
            seq: self.seq,
        });
    }

    fn emit(&mut self, event: AgentStreamEvent) {
        self.stream.push(event);
    }
}

/// Helper for tests: ledger status lookup.
pub fn ledger_status(state: &AgentRunState, tool_call_id: &str) -> Option<ToolExecutionStatus> {
    state
        .tool_execution_ledger
        .get(tool_call_id)
        .map(|r| r.status)
}
