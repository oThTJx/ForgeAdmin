//! Conversation memory for Agent runs.

use forge_contracts::agent::AgentMessage;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ConversationMemory {
    pub conversation_id: String,
    pub messages: Vec<AgentMessage>,
}

impl ConversationMemory {
    pub fn new(conversation_id: impl Into<String>) -> Self {
        Self {
            conversation_id: conversation_id.into(),
            messages: Vec::new(),
        }
    }

    pub fn append(&mut self, message: AgentMessage) {
        self.messages.push(message);
    }

    pub fn extend_from(&mut self, messages: &[AgentMessage]) {
        self.messages.extend(messages.iter().cloned());
    }
}
