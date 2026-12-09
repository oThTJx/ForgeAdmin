//! Explicit outbox effect helpers for the agent driver.

use forge_contracts::agent::{AgentEffect, EffectStatus, PendingEffect, ToolCallKey};
use uuid::Uuid;

pub fn pending_effects_for(
    run_id: &str,
    transition_version: u64,
    effects: Vec<AgentEffect>,
) -> Vec<PendingEffect> {
    effects
        .into_iter()
        .enumerate()
        .map(|(i, effect)| {
            let scope_key = match &effect {
                AgentEffect::CallModel(req) => format!("model:{}", req.turn),
                AgentEffect::ExecuteTool { tool_call_key } => {
                    format!("tool:{}", tool_call_key.as_str())
                }
            };
            PendingEffect {
                effect_id: Uuid::new_v4().to_string(),
                run_id: run_id.to_string(),
                scope_key,
                transition_version,
                sequence: i as u64,
                effect,
                status: EffectStatus::Pending,
                attempts: 0,
            }
        })
        .collect()
}

pub fn tool_idempotency_key(run_id: &str, tool_call_key: &ToolCallKey) -> String {
    format!("assistant:{run_id}:{}", tool_call_key.as_str())
}
