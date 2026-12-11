//! Tool approval decisions keyed by stable tool-call key.

use crate::tool::ToolHandler;
use forge_contracts::agent::{
    AgentApprovalPolicy, AgentContractResult, AgentRunState, ApprovalDecision, ApprovalEntry,
    PendingToolCall, ToolCallKey, ToolExecutionStatus, ToolOrigin, ToolSchema,
};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalAction {
    Execute,
    NeedApproval,
    Denied { reason: String },
    AlreadyDecided { approved: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DrainOutcome {
    Executed {
        tool_call_key: ToolCallKey,
    },
    PausedForApproval {
        tool_call_keys: Vec<ToolCallKey>,
    },
    BatchComplete,
    StoppedUnknown {
        tool_call_key: ToolCallKey,
        code: String,
    },
}

/// Stale approval contract detected at execution time (TOCTOU).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalStale {
    pub code: &'static str,
    pub message: String,
}

/// Revalidate a frozen approval against the live tool + principal + arguments.
pub fn revalidate_approval(
    call: &PendingToolCall,
    entry: &ApprovalEntry,
    live_tool: Option<&ToolSchema>,
    permission: Option<&str>,
    principal: &crate::tool::AgentPrincipal,
) -> Result<(), ApprovalStale> {
    let Some(tool) = live_tool else {
        return Err(ApprovalStale {
            code: "APPROVAL_STALE",
            message: format!("tool `{}` no longer registered", call.name),
        });
    };
    if !entry.schema_hash.is_empty() && entry.schema_hash != tool.fingerprint.schema_hash {
        return Err(ApprovalStale {
            code: "APPROVAL_STALE",
            message: "tool schema changed after approval".into(),
        });
    }
    if !entry.policy_hash.is_empty() && entry.policy_hash != tool.fingerprint.policy_hash {
        return Err(ApprovalStale {
            code: "APPROVAL_STALE",
            message: "tool policy changed after approval".into(),
        });
    }
    if !entry.arguments_hash.is_empty() {
        let live_hash = forge_contracts::canonical::canonical_json_sha256(&call.arguments);
        if live_hash != entry.arguments_hash {
            return Err(ApprovalStale {
                code: "APPROVAL_STALE",
                message: "tool arguments changed after approval".into(),
            });
        }
    }
    if let Some(code) = permission {
        if !principal.has_permission(code) {
            return Err(ApprovalStale {
                code: "APPROVAL_STALE",
                message: "principal lost permission for tool".into(),
            });
        }
    }
    Ok(())
}

/// Classifies pending calls against durable approvals. It never performs I/O;
/// the leased driver owns execution.
#[derive(Default)]
pub struct ApprovalExecutor;

impl ApprovalExecutor {
    pub fn new() -> Self {
        Self
    }

    /// Classify a durable pending call against its approval entry (no I/O).
    pub fn classify(call: &PendingToolCall, entry: Option<&ApprovalEntry>) -> ApprovalAction {
        if !call.requires_approval() {
            return ApprovalAction::Execute;
        }
        let Some(entry) = entry else {
            return ApprovalAction::NeedApproval;
        };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        if entry.expires_at_unix < now && entry.decision == ApprovalDecision::Pending {
            return ApprovalAction::Denied {
                reason: "approval expired".into(),
            };
        }
        match entry.decision {
            ApprovalDecision::Pending => ApprovalAction::NeedApproval,
            ApprovalDecision::Approved => ApprovalAction::AlreadyDecided { approved: true },
            ApprovalDecision::Denied => ApprovalAction::AlreadyDecided { approved: false },
        }
    }

    /// Walk pending calls in provider order until the first undecided
    /// approval-required call. Never invokes handlers.
    pub fn next_executable(state: &AgentRunState) -> AgentContractResult<DrainOutcome> {
        let mut paused = Vec::new();
        for call in &state.pending_tool_calls {
            let key = call.tool_call_key.clone();
            if state
                .tool_execution_ledger
                .get(key.as_str())
                .is_some_and(|r| {
                    matches!(
                        r.status,
                        ToolExecutionStatus::Succeeded | ToolExecutionStatus::Reconciled
                    )
                })
            {
                continue;
            }
            if state
                .tool_execution_ledger
                .get(key.as_str())
                .is_some_and(|r| r.status == ToolExecutionStatus::Unknown)
            {
                return Ok(DrainOutcome::StoppedUnknown {
                    tool_call_key: key,
                    code: "TOOL_OUTCOME_UNKNOWN".into(),
                });
            }
            let entry = state.approval_state.entry(key.as_str());
            match Self::classify(call, entry) {
                ApprovalAction::Execute | ApprovalAction::AlreadyDecided { approved: true } => {
                    return Ok(DrainOutcome::Executed { tool_call_key: key });
                }
                ApprovalAction::AlreadyDecided { approved: false } => {
                    return Ok(DrainOutcome::Executed { tool_call_key: key });
                }
                ApprovalAction::NeedApproval => {
                    paused.push(key);
                    break;
                }
                ApprovalAction::Denied { .. } => {
                    paused.push(key);
                    break;
                }
            }
        }
        if paused.is_empty() {
            Ok(DrainOutcome::BatchComplete)
        } else {
            Ok(DrainOutcome::PausedForApproval {
                tool_call_keys: paused,
            })
        }
    }
}

/// Helper: mark crash recovery on a resumed state.
pub fn recover_after_crash(state: &mut AgentRunState) {
    state.tool_execution_ledger.recover_crash();
}

pub fn schema_for(def_name: &str, hash: &str) -> ToolSchema {
    let mut schema = ToolSchema::from_parts(
        def_name,
        def_name,
        json!({"type": "object", "properties": {}, "additionalProperties": false}),
        None,
        ToolOrigin::BuiltIn {
            name: def_name.into(),
        },
        AgentApprovalPolicy::None,
        "tool.invoke",
        "read_only",
        "not_applicable",
    );
    // Tests that pin a literal hash keep that identity for drift checks.
    schema.fingerprint.schema_hash = hash.into();
    schema
}

/// Register a counting handler used by approval tests.
pub struct CountingTool {
    pub hits: Arc<AtomicUsize>,
}

impl ToolHandler for CountingTool {
    fn invoke<'a>(&'a self, _ctx: crate::tool::ToolContext<'a>) -> crate::tool::ToolFuture<'a> {
        let hits = self.hits.clone();
        Box::pin(async move {
            hits.fetch_add(1, Ordering::SeqCst);
            Ok(Value::String("executed".into()))
        })
    }
}
