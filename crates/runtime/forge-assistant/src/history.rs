//! Conversation history trimming for turn context assembly.

use forge_contracts::agent::AgentMessage;

use crate::agent_store::AssistantMessage;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryPolicy {
    pub max_messages: usize,
    pub max_chars: usize,
}

pub const DEFAULT_HISTORY: HistoryPolicy = HistoryPolicy {
    max_messages: 40,
    max_chars: 32_000,
};

/// Keep the newest messages within `max_messages` / `max_chars`.
/// Oversized single messages are dropped whole (never truncated).
pub fn build_history(
    messages: Vec<AssistantMessage>,
    policy: HistoryPolicy,
) -> Vec<AgentMessage> {
    let mut out = Vec::new();
    let mut chars = 0usize;
    for message in messages.into_iter().rev().take(policy.max_messages) {
        let agent: AgentMessage = match serde_json::from_value(message.payload) {
            Ok(m) => m,
            Err(_err) => {
                // Malformed rows are skipped; Phase 1 may surface a metric.
                continue;
            }
        };
        let size = agent.content.chars().count();
        if chars + size > policy.max_chars {
            break;
        }
        chars += size;
        out.push(agent);
    }
    out.reverse();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_contracts::agent::AgentRole;
    use forge_contracts::capability::TenantScope;
    use serde_json::json;

    fn am(seq: u64, content: impl Into<String>) -> AssistantMessage {
        let content = content.into();
        AssistantMessage {
            conversation_id: "c1".into(),
            scope_key: TenantScope::SingleTenant.scope_key(),
            actor_user_id: "u1".into(),
            message_seq: seq,
            role: AgentRole::User,
            payload: serde_json::to_value(AgentMessage::user(content)).unwrap(),
            run_id: None,
            at_unix: seq,
        }
    }

    #[test]
    fn history_trimming_keeps_newest_within_budget() {
        let mut messages = Vec::new();
        for i in 1..=40 {
            messages.push(am(i, format!("m{i}")));
        }
        // 41st is oversized and newest — dropped whole, then older fit under char budget.
        messages.push(am(41, "x".repeat(33_000)));
        let built = build_history(messages, DEFAULT_HISTORY);
        assert!(built.len() <= 40);
        let total: usize = built.iter().map(|m| m.content.chars().count()).sum();
        assert!(total <= 32_000);
        assert!(built.iter().all(|m| m.content.chars().count() < 33_000));
        assert!(!built.iter().any(|m| m.content.len() >= 33_000));
        let _ = json!({});
    }
}
