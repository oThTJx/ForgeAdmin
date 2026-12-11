//! Agent event projection and durable-first sink (design §10.6.1, §14).

use std::sync::Arc;

use forge_agent::AgentEventSink;
use forge_contracts::agent::{
    AgentApprovalPolicy, AgentContractError, AgentContractResult, AgentStreamEvent, ToolOrigin,
};
use forge_contracts::capability::{EffectClass, TenantScope};

use crate::agent_store::{AssistantAgentStore, AssistantRunEvent, AssistantRunEventKind};

/// Risk projection for an approval event. Authorization is still rechecked at
/// execution; this is display metadata only.
pub fn effect_for_approval(approval: AgentApprovalPolicy) -> EffectClass {
    match approval {
        AgentApprovalPolicy::None => EffectClass::ReadOnly,
        AgentApprovalPolicy::ConfirmByActor => EffectClass::Mutating,
        AgentApprovalPolicy::IndependentReview => EffectClass::Destructive,
    }
}

pub fn tool_summary(origin: &ToolOrigin) -> String {
    match origin {
        ToolOrigin::Capability { id, version } => format!("{id} {version}"),
        ToolOrigin::BuiltIn { name } => name.clone(),
        ToolOrigin::ExternalMcp { namespace } => format!("mcp:{namespace}"),
    }
}

/// Sanitize tool output for durable events: citations + summary, no debug/raw bodies.
pub fn project_tool_result_payload(output: serde_json::Value) -> serde_json::Value {
    use serde_json::{json, Value};
    let obj = output.as_object();
    let tool = obj
        .and_then(|o| o.get("tool"))
        .and_then(|v| v.as_str())
        .unwrap_or("tool")
        .to_string();
    let failed = obj
        .map(|o| {
            o.get("status")
                .and_then(|v| v.as_str())
                .is_some_and(|s| s == "failed" || s == "error")
                || o.contains_key("error")
                || o.contains_key("error_code")
        })
        .unwrap_or(false);
    let status = if failed { "failed" } else { "ok" };
    let summary = obj
        .and_then(|o| o.get("summary"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .or_else(|| {
            obj.and_then(|o| o.get("error"))
                .and_then(|v| v.as_str())
                .map(str::to_string)
        })
        .unwrap_or_else(|| {
            if failed {
                "tool failed".into()
            } else {
                "ok".into()
            }
        });
    let citations = obj
        .and_then(|o| o.get("citations"))
        .cloned()
        .or_else(|| {
            obj.and_then(|o| o.get("hits")).and_then(|hits| {
                let arr = hits.as_array()?;
                let mapped: Vec<Value> = arr
                    .iter()
                    .filter_map(|hit| {
                        let h = hit.as_object()?;
                        Some(json!({
                            "path": h.get("path")?,
                            "version": h.get("version").cloned().unwrap_or(Value::String(String::new())),
                            "heading": h.get("heading").cloned().unwrap_or(Value::Null),
                            "char_offset": h.get("char_offset").cloned().unwrap_or(json!(0)),
                            "snippet": h.get("snippet").cloned().unwrap_or(Value::String(String::new())),
                        }))
                    })
                    .collect();
                Some(Value::Array(mapped))
            })
        })
        .unwrap_or_else(|| Value::Array(vec![]));
    let citations = if failed {
        Value::Array(vec![])
    } else {
        citations
    };
    json!({
        "tool": tool,
        "status": status,
        "summary": summary,
        "citations": citations,
    })
}

/// Project a driver-facing event into the durable assistant event kind.
pub fn project_event(event: AgentStreamEvent) -> AssistantRunEventKind {
    match event {
        AgentStreamEvent::MessageStarted { attempt_id } => {
            AssistantRunEventKind::MessageStarted { attempt_id }
        }
        AgentStreamEvent::TextDelta { attempt_id, text } => {
            AssistantRunEventKind::TextDelta { attempt_id, text }
        }
        AgentStreamEvent::MessageInterrupted { attempt_id } => {
            AssistantRunEventKind::MessageInterrupted { attempt_id }
        }
        AgentStreamEvent::MessageRestarted { attempt_id } => {
            AssistantRunEventKind::MessageRestarted { attempt_id }
        }
        AgentStreamEvent::MessageCompleted { attempt_id } => {
            AssistantRunEventKind::MessageCompleted { attempt_id }
        }
        AgentStreamEvent::ToolCallStarted {
            tool_call_key,
            tool,
        } => AssistantRunEventKind::ToolCallStarted {
            tool_call_key: tool_call_key.as_str().to_string(),
            tool,
        },
        AgentStreamEvent::ToolResult {
            tool_call_key,
            output,
        } => AssistantRunEventKind::ToolResult {
            tool_call_key: tool_call_key.as_str().to_string(),
            output: project_tool_result_payload(output),
        },
        AgentStreamEvent::ApprovalRequired {
            tool_call_key,
            origin,
            approval,
            arguments_preview,
            expires_at_unix,
        } => AssistantRunEventKind::ApprovalRequired {
            summary: tool_summary(&origin),
            tool_call_key: tool_call_key.as_str().to_string(),
            origin,
            effect: effect_for_approval(approval),
            arguments_preview,
            expires_at_unix,
        },
        AgentStreamEvent::ApprovalDecided {
            tool_call_key,
            approved,
            decided_by_user_id,
        } => AssistantRunEventKind::ApprovalDecided {
            tool_call_key: tool_call_key.as_str().to_string(),
            approved,
            decided_by_user_id,
        },
    }
}

/// Optional post-append SLO observer (best-effort; never fails the emit).
pub type EventAppendObserver = Arc<dyn Fn(&str, &AssistantRunEventKind) + Send + Sync>;

/// Persists each event before returning; live readers poll the event table.
pub struct StoreEventSink {
    store: Arc<dyn AssistantAgentStore>,
    run_id: String,
    tenant: TenantScope,
    scope_key: String,
    actor_user_id: String,
    conversation_id: String,
    on_appended: Option<EventAppendObserver>,
}

impl StoreEventSink {
    pub fn new(
        store: Arc<dyn AssistantAgentStore>,
        run_id: impl Into<String>,
        tenant: TenantScope,
        scope_key: impl Into<String>,
        actor_user_id: impl Into<String>,
        conversation_id: impl Into<String>,
    ) -> Self {
        Self {
            store,
            run_id: run_id.into(),
            tenant,
            scope_key: scope_key.into(),
            actor_user_id: actor_user_id.into(),
            conversation_id: conversation_id.into(),
            on_appended: None,
        }
    }

    pub fn with_observer(mut self, on_appended: EventAppendObserver) -> Self {
        self.on_appended = Some(on_appended);
        self
    }
}

impl AgentEventSink for StoreEventSink {
    fn emit<'a>(
        &'a self,
        event: AgentStreamEvent,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = AgentContractResult<()>> + Send + 'a>>
    {
        Box::pin(async move {
            let kind = project_event(event);
            let event = AssistantRunEvent {
                run_id: self.run_id.clone(),
                tenant: self.tenant.clone(),
                scope_key: self.scope_key.clone(),
                actor_user_id: self.actor_user_id.clone(),
                conversation_id: self.conversation_id.clone(),
                seq: 0, // ignored; store allocates
                kind: kind.clone(),
                at_unix: now_unix(),
            };
            self.store
                .append_event(event)
                .await
                .map_err(|e| AgentContractError::Message(e.to_string()))?;
            // Record after persist — never before; never fail the turn.
            if let Some(obs) = &self.on_appended {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    obs(&self.run_id, &kind);
                }));
            }
            Ok(())
        })
    }
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
