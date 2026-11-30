use crate::error::{AgentError, AgentResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Minimal checkpoint (ADR-009): latest put wins; no intermediate write stream.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Checkpoint {
    pub run_id: String,
    pub seq: u64,
    pub payload: Value,
}

pub trait Checkpointer: Send + Sync {
    fn put(&self, cp: Checkpoint) -> AgentResult<()>;
    fn get(&self, run_id: &str) -> AgentResult<Option<Checkpoint>>;
}

#[derive(Clone, Default)]
pub struct MemoryCheckpointer {
    inner: Arc<Mutex<HashMap<String, Checkpoint>>>,
}

impl MemoryCheckpointer {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Checkpointer for MemoryCheckpointer {
    fn put(&self, cp: Checkpoint) -> AgentResult<()> {
        let mut map = self
            .inner
            .lock()
            .map_err(|_| AgentError::Checkpoint("poison".into()))?;
        map.insert(cp.run_id.clone(), cp);
        Ok(())
    }

    fn get(&self, run_id: &str) -> AgentResult<Option<Checkpoint>> {
        let map = self
            .inner
            .lock()
            .map_err(|_| AgentError::Checkpoint("poison".into()))?;
        Ok(map.get(run_id).cloned())
    }
}
