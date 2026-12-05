//! Conversation persistence (memory implementation for engine tests).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SessionId(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnRole {
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    pub role: TurnRole,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ConversationState {
    pub summary: String,
    pub turns: Vec<Turn>,
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("store unavailable: {0}")]
    Unavailable(String),
    #[error("not found")]
    NotFound,
}

pub trait ConversationStore: Send + Sync {
    fn load(&self, id: &SessionId) -> Result<Option<ConversationState>, StoreError>;
    fn append(&self, id: &SessionId, turn: Turn) -> Result<(), StoreError>;
    fn summarize(&self, id: &SessionId, keep: usize) -> Result<(), StoreError>;
}

#[derive(Debug, Default)]
pub struct MemoryConversationStore {
    inner: Mutex<HashMap<String, ConversationState>>,
}

impl MemoryConversationStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl ConversationStore for MemoryConversationStore {
    fn load(&self, id: &SessionId) -> Result<Option<ConversationState>, StoreError> {
        Ok(self.inner.lock().expect("poison").get(&id.0).cloned())
    }

    fn append(&self, id: &SessionId, turn: Turn) -> Result<(), StoreError> {
        let mut guard = self.inner.lock().expect("poison");
        let state = guard.entry(id.0.clone()).or_default();
        state.turns.push(turn);
        Ok(())
    }

    fn summarize(&self, id: &SessionId, keep: usize) -> Result<(), StoreError> {
        let mut guard = self.inner.lock().expect("poison");
        let state = guard.get_mut(&id.0).ok_or(StoreError::NotFound)?;
        if state.turns.len() <= keep {
            return Ok(());
        }
        let drop_n = state.turns.len() - keep;
        let dropped: Vec<_> = state.turns.drain(0..drop_n).collect();
        let summary_bits: Vec<_> = dropped
            .iter()
            .map(|t| format!("{:?}: {}", t.role, t.content))
            .collect();
        if !state.summary.is_empty() {
            state.summary.push('\n');
        }
        state.summary.push_str(&summary_bits.join("\n"));
        Ok(())
    }
}
