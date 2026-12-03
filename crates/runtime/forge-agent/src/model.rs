//! Runtime re-exports and durable Agent run stores.

use forge_contracts::agent::{
    AgentContractError, AgentContractResult, AgentRunState, AgentRunStore, AgentStoreFuture,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// In-memory [`AgentRunStore`] for tests.
#[derive(Clone, Default)]
pub struct MemoryAgentRunStore {
    inner: Arc<Mutex<HashMap<String, AgentRunState>>>,
}

impl MemoryAgentRunStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl AgentRunStore for MemoryAgentRunStore {
    fn save<'a>(&'a self, state: &'a AgentRunState) -> AgentStoreFuture<'a, ()> {
        Box::pin(async move {
            let mut map = self
                .inner
                .lock()
                .map_err(|_| AgentContractError::Message("poison".into()))?;
            map.insert(state.run_id.clone(), state.clone());
            Ok(())
        })
    }

    fn load<'a>(&'a self, run_id: &'a str) -> AgentStoreFuture<'a, Option<AgentRunState>> {
        Box::pin(async move {
            let map = self
                .inner
                .lock()
                .map_err(|_| AgentContractError::Message("poison".into()))?;
            Ok(map.get(run_id).cloned())
        })
    }

    fn delete<'a>(&'a self, run_id: &'a str) -> AgentStoreFuture<'a, ()> {
        Box::pin(async move {
            let mut map = self
                .inner
                .lock()
                .map_err(|_| AgentContractError::Message("poison".into()))?;
            map.remove(run_id);
            Ok(())
        })
    }
}

/// File-backed store: one JSON file per run under `root`.
#[derive(Clone)]
pub struct FileAgentRunStore {
    root: PathBuf,
}

impl FileAgentRunStore {
    pub fn new(root: impl Into<PathBuf>) -> AgentContractResult<Self> {
        let root = root.into();
        std::fs::create_dir_all(&root).map_err(|e| AgentContractError::Message(e.to_string()))?;
        Ok(Self { root })
    }

    fn path_for(&self, run_id: &str) -> PathBuf {
        let safe: String = run_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.root.join(format!("{safe}.json"))
    }
}

impl AgentRunStore for FileAgentRunStore {
    fn save<'a>(&'a self, state: &'a AgentRunState) -> AgentStoreFuture<'a, ()> {
        Box::pin(async move {
            let path = self.path_for(&state.run_id);
            let bytes = state.to_json()?;
            std::fs::write(path, bytes).map_err(|e| AgentContractError::Message(e.to_string()))
        })
    }

    fn load<'a>(&'a self, run_id: &'a str) -> AgentStoreFuture<'a, Option<AgentRunState>> {
        Box::pin(async move {
            let path = self.path_for(run_id);
            if !Path::new(&path).exists() {
                return Ok(None);
            }
            let bytes =
                std::fs::read(path).map_err(|e| AgentContractError::Message(e.to_string()))?;
            Ok(Some(AgentRunState::from_json(&bytes)?))
        })
    }

    fn delete<'a>(&'a self, run_id: &'a str) -> AgentStoreFuture<'a, ()> {
        Box::pin(async move {
            let path = self.path_for(run_id);
            if path.exists() {
                std::fs::remove_file(path)
                    .map_err(|e| AgentContractError::Message(e.to_string()))?;
            }
            Ok(())
        })
    }
}
