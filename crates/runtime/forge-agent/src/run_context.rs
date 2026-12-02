//! Typed run context shared by tools, guardrails, and stream drivers.

use crate::memory::ConversationMemory;
use forge_contracts::agent::{AgentRunState, TokenUsage};
use forge_contracts::obs::TraceContext;
use forge_kernel::core::Cancellation;
use std::sync::Arc;
use std::time::Duration;

pub struct AgentRunContext<Deps> {
    pub run_id: String,
    pub conversation_id: String,
    pub deps: Deps,
    pub usage: TokenUsage,
    pub deadline: Option<Duration>,
    pub cancel: Cancellation,
    pub retry_count: u32,
    pub trace: TraceContext,
    pub memory: ConversationMemory,
}

impl<Deps> AgentRunContext<Deps> {
    pub fn from_state(state: &AgentRunState, deps: Deps, cancel: Cancellation) -> Self {
        let mut memory = ConversationMemory::new(&state.conversation_id);
        memory.extend_from(&state.messages);
        Self {
            run_id: state.run_id.clone(),
            conversation_id: state.conversation_id.clone(),
            deps,
            usage: state.usage,
            deadline: None,
            cancel,
            retry_count: 0,
            trace: state.trace_context.clone(),
            memory,
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    pub fn bump_retry(&mut self) {
        self.retry_count = self.retry_count.saturating_add(1);
    }
}

pub type SharedRunContext<Deps> = Arc<AgentRunContext<Deps>>;
