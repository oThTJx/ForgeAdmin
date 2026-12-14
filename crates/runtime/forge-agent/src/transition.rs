//! Pure Agent run-state reducer (no I/O).

use forge_contracts::agent::{
    AgentEffect, AgentRunState, AgentRunStatus, AgentStreamEvent, ApprovalDecision, ModelResponse,
    ToolCallKey, ToolExecutionStatus,
};
use serde_json::Value;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq)]
pub enum AgentTransition {
    ModelCompleted(ModelResponse),
    ModelInterrupted {
        attempt_id: String,
        reason: String,
    },
    Approve {
        tool_call_key: ToolCallKey,
        reviewer_id: String,
    },
    Reject {
        tool_call_key: ToolCallKey,
        reviewer_id: String,
        reason: String,
    },
    ToolSucceeded {
        tool_call_key: ToolCallKey,
        output: Value,
    },
    ToolFailed {
        tool_call_key: ToolCallKey,
        code: String,
        message: String,
    },
    ToolUnknown {
        tool_call_key: ToolCallKey,
        code: String,
    },
    Reconcile {
        tool_call_key: ToolCallKey,
        result: Value,
    },
    Recover {
        attempt_id: String,
    },
    Cancel {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct TransitionResult {
    pub next_state: AgentRunState,
    pub effects: Vec<AgentEffect>,
    pub events: Vec<AgentStreamEvent>,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum AgentTransitionError {
    #[error("invalid transition: {0}")]
    Invalid(String),
}

impl From<forge_contracts::agent::AgentContractError> for AgentTransitionError {
    fn from(value: forge_contracts::agent::AgentContractError) -> Self {
        Self::Invalid(value.to_string())
    }
}

/// Pure reducer: clone → mutate → derive effects/events. Never performs I/O.
pub fn reduce(
    state: &AgentRunState,
    transition: AgentTransition,
) -> Result<TransitionResult, AgentTransitionError> {
    let before = state.clone();
    let mut next = state.clone();
    let mut events = Vec::new();

    match transition {
        AgentTransition::ModelCompleted(response) => {
            next.apply_model_response(response)?;
        }
        AgentTransition::ModelInterrupted { attempt_id, reason } => {
            if next.status != AgentRunStatus::AwaitingModel {
                return Err(AgentTransitionError::Invalid(format!(
                    "model interrupted while {:?}",
                    next.status
                )));
            }
            next.status = AgentRunStatus::OutcomeUnknown;
            next.failure_message = Some(format!("model interrupted ({attempt_id}): {reason}"));
            events.push(AgentStreamEvent::MessageInterrupted { attempt_id });
        }
        AgentTransition::Approve {
            tool_call_key,
            reviewer_id,
        } => {
            next.resolve_approval(
                tool_call_key.as_str(),
                ApprovalDecision::Approved,
                None,
                Some(reviewer_id.clone()),
            )?;
            events.push(AgentStreamEvent::ApprovalDecided {
                tool_call_key,
                approved: true,
                decided_by_user_id: reviewer_id,
            });
        }
        AgentTransition::Reject {
            tool_call_key,
            reviewer_id,
            reason,
        } => {
            next.resolve_approval(
                tool_call_key.as_str(),
                ApprovalDecision::Denied,
                Some(reason.clone()),
                Some(reviewer_id.clone()),
            )?;
            events.push(AgentStreamEvent::ApprovalDecided {
                tool_call_key: tool_call_key.clone(),
                approved: false,
                decided_by_user_id: reviewer_id,
            });
            // Denied calls become a synthetic tool result when drained.
            if next.status == AgentRunStatus::AwaitingTools {
                let denial = serde_json::json!({
                    "denied": true,
                    "reason": reason,
                });
                next.apply_one_tool_result(tool_call_key.as_str(), denial.to_string())?;
                events.push(AgentStreamEvent::ToolResult {
                    tool_call_key,
                    output: denial,
                });
            }
        }
        AgentTransition::ToolSucceeded {
            tool_call_key,
            output,
        } => {
            let key = tool_call_key.as_str();
            if let Some(rec) = next.tool_execution_ledger.get(key) {
                if rec.status == ToolExecutionStatus::InFlight {
                    let _ = next
                        .tool_execution_ledger
                        .mark_succeeded(key, output.clone());
                }
            }
            next.apply_one_tool_result(key, output.to_string())?;
            events.push(AgentStreamEvent::ToolResult {
                tool_call_key,
                output,
            });
        }
        AgentTransition::ToolFailed {
            tool_call_key,
            code,
            message,
        } => {
            let key = tool_call_key.as_str();
            let _ = next
                .tool_execution_ledger
                .mark_failed(key, format!("{code}: {message}"));
            let payload = serde_json::json!({
                "error": true,
                "code": code,
                "message": message,
            });
            next.apply_one_tool_result(key, payload.to_string())?;
            events.push(AgentStreamEvent::ToolResult {
                tool_call_key,
                output: payload,
            });
        }
        AgentTransition::ToolUnknown {
            tool_call_key,
            code,
        } => {
            let key = tool_call_key.as_str();
            let _ = next.tool_execution_ledger.mark_unknown(key);
            next.status = AgentRunStatus::OutcomeUnknown;
            next.failure_message = Some(format!("tool {key} unknown: {code}"));
            events.push(AgentStreamEvent::ToolResult {
                tool_call_key,
                output: serde_json::json!({
                    "unknown": true,
                    "code": code,
                }),
            });
        }
        AgentTransition::Reconcile {
            tool_call_key,
            result,
        } => {
            let key = tool_call_key.as_str();
            next.tool_execution_ledger
                .mark_reconciled(key, result.clone())?;
            next.apply_one_tool_result(key, result.to_string())?;
            events.push(AgentStreamEvent::ToolResult {
                tool_call_key,
                output: result,
            });
        }
        AgentTransition::Recover { attempt_id } => {
            next.tool_execution_ledger.recover_crash();
            next.status = AgentRunStatus::AwaitingModel;
            next.failure_message = None;
            let mut metadata = next.model_call_metadata();
            if let Some(object) = metadata.as_object_mut() {
                object.insert("attempt_id".into(), serde_json::json!(attempt_id.clone()));
            }
            next.pending_model_call = Some(forge_contracts::agent::ModelRequest {
                run_id: next.run_id.clone(),
                turn: next.turn.saturating_add(1),
                system: next.system.clone(),
                messages: next.messages.clone(),
                tools: next.tools.clone(),
                metadata,
            });
            events.push(AgentStreamEvent::MessageRestarted { attempt_id });
        }
        AgentTransition::Cancel { reason } => {
            next.cancel();
            next.failure_message = Some(reason);
        }
    }

    // Illegal transitions must not mutate (caller compares); reduce always returns a clone.
    let _ = before;
    let effects = effects_for(&next, &mut events);
    Ok(TransitionResult {
        next_state: next,
        effects,
        events,
    })
}

fn effects_for(state: &AgentRunState, events: &mut Vec<AgentStreamEvent>) -> Vec<AgentEffect> {
    match state.status {
        AgentRunStatus::AwaitingModel => {
            if let Some(req) = &state.pending_model_call {
                vec![AgentEffect::CallModel(req.clone())]
            } else {
                Vec::new()
            }
        }
        AgentRunStatus::AwaitingTools => {
            // One ExecuteTool at a time — next executable call.
            if let Some(call) = state.executable_prefix().into_iter().next() {
                events.push(AgentStreamEvent::ToolCallStarted {
                    tool_call_key: call.tool_call_key.clone(),
                    tool: call.origin.clone(),
                });
                vec![AgentEffect::ExecuteTool {
                    tool_call_key: call.tool_call_key,
                }]
            } else {
                Vec::new()
            }
        }
        AgentRunStatus::AwaitingApproval => {
            for call in state.pending_approval_calls() {
                let expires_at_unix = state
                    .approval_state
                    .entry(call.tool_call_key.as_str())
                    .map(|e| e.expires_at_unix)
                    .unwrap_or(0);
                events.push(AgentStreamEvent::ApprovalRequired {
                    tool_call_key: call.tool_call_key.clone(),
                    origin: call.origin.clone(),
                    approval: call.approval,
                    arguments_preview: call.arguments.clone(),
                    expires_at_unix,
                });
            }
            Vec::new()
        }
        _ => Vec::new(),
    }
}
