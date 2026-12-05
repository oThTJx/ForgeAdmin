//! Context budget and prompt assembly (Plan 3B Task 9).

use crate::profile::AssistantProfile;
use crate::store::{ConversationState, TurnRole};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextBudget {
    pub max_tokens: usize,
    pub summary_tokens: usize,
}

impl Default for ContextBudget {
    fn default() -> Self {
        Self {
            max_tokens: 8_000,
            summary_tokens: 512,
        }
    }
}

/// Fixed section order for the model prompt.
pub fn assemble_prompt(
    profile: &AssistantProfile,
    state: &ConversationState,
    budget: ContextBudget,
) -> String {
    let mut sections = Vec::new();
    sections.push(format!(
        "# identity\naudience={:?}\nlocale={}",
        profile.audience, profile.locale
    ));
    sections.push(format!("# instructions\n{}", profile.instructions));
    if !profile.skills.is_empty() {
        sections.push(format!("# skills\n{}", profile.skills.join(", ")));
    }
    if !state.summary.is_empty() {
        let summary = truncate(&state.summary, budget.summary_tokens);
        sections.push(format!("# summary\n{summary}"));
    }
    let mut turns = String::new();
    for t in &state.turns {
        let role = match t.role {
            TurnRole::User => "user",
            TurnRole::Assistant => "assistant",
            TurnRole::Tool => "tool",
        };
        turns.push_str(&format!("{role}: {}\n", t.content));
    }
    sections.push(format!("# recent_turns\n{turns}"));
    let mut out = sections.join("\n\n");
    // Rough char budget (~4 chars/token).
    let max_chars = budget.max_tokens.saturating_mul(4);
    if out.len() > max_chars {
        out.truncate(max_chars);
    }
    out
}

fn truncate(s: &str, tokens: usize) -> String {
    let max = tokens.saturating_mul(4);
    if s.len() <= max {
        s.to_string()
    } else {
        s.chars().take(max).collect()
    }
}
