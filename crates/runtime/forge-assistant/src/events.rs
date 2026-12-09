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
            output,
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

/// Persists each event before returning; live readers poll the event table.
pub struct StoreEventSink {
    store: Arc<dyn AssistantAgentStore>,
    run_id: String,
    tenant: TenantScope,
    scope_key: String,
    actor_user_id: String,
    conversation_id: String,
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
        }
    }
}

impl AgentEventSink for StoreEventSink {
    fn emit<'a>(
        &'a self,
        event: AgentStreamEvent,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = AgentContractResult<()>> + Send + 'a>>
    {
        Box::pin(async move {
            // Allocate from the durable max so state-changing events committed
            // by the store between delta emits cannot collide.
            let current = self
                .store
                .events_after(
                    &self.actor_user_id,
                    &self.scope_key,
                    &self.run_id,
                    0,
                    10_000,
                )
                .await
                .map_err(|e| AgentContractError::Message(e.to_string()))?
                .last()
                .map(|e| e.seq + 1)
                .unwrap_or(1);
            let seq = current;
            let event = AssistantRunEvent {
                run_id: self.run_id.clone(),
                tenant: self.tenant.clone(),
                scope_key: self.scope_key.clone(),
                actor_user_id: self.actor_user_id.clone(),
                conversation_id: self.conversation_id.clone(),
                seq,
                kind: project_event(event),
                at_unix: now_unix(),
            };
            self.store
                .save_event(event, seq)
                .await
                .map_err(|e| AgentContractError::Message(e.to_string()))?;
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
