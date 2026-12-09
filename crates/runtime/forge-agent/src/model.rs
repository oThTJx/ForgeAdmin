//! Runtime re-exports and durable Agent run stores.

use forge_contracts::agent::{
    AgentContractError, AgentContractResult, AgentRunClaim, AgentRunState, AgentRunStore,
    AgentStreamEvent as DurableAgentStreamEvent, EffectStatus, FencingToken, PendingEffect,
    VersionedStoreFuture,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// In-memory [`AgentRunStore`] for tests.
#[derive(Clone, Default)]
pub struct MemoryAgentRunStore {
    inner: Arc<Mutex<HashMap<String, (u64, AgentRunState)>>>,
    events: Arc<Mutex<HashMap<String, Vec<DurableAgentStreamEvent>>>>,
    fencing: Arc<Mutex<HashMap<String, u64>>>,
    effects: Arc<Mutex<HashMap<String, Vec<PendingEffect>>>>,
}

impl MemoryAgentRunStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn claim(run_id: &str, version: u64) -> AgentRunClaim {
        AgentRunClaim {
            run_id: run_id.to_string(),
            version,
        }
    }

    /// Inspect queued effects (tests/observability).
    pub fn effects(&self, run_id: &str) -> Vec<PendingEffect> {
        self.effects
            .lock()
            .map(|queue| queue.get(run_id).cloned().unwrap_or_default())
            .unwrap_or_default()
    }
}

impl AgentRunStore for MemoryAgentRunStore {
    fn load_versioned<'a>(
        &'a self,
        run_id: &'a str,
    ) -> VersionedStoreFuture<'a, Option<(AgentRunClaim, AgentRunState)>> {
        Box::pin(async move {
            let map = self
                .inner
                .lock()
                .map_err(|_| AgentContractError::Message("poison".into()))?;
            Ok(map
                .get(run_id)
                .map(|(v, s)| (Self::claim(run_id, *v), s.clone())))
        })
    }

    fn save_versioned<'a>(
        &'a self,
        state: &'a AgentRunState,
        expected_version: Option<u64>,
    ) -> VersionedStoreFuture<'a, AgentRunClaim> {
        Box::pin(async move {
            let mut map = self
                .inner
                .lock()
                .map_err(|_| AgentContractError::Message("poison".into()))?;
            let current = map.get(&state.run_id).map(|(v, _)| *v);
            if current != expected_version {
                return Err(AgentContractError::Message(format!(
                    "version conflict: expected {expected_version:?}, found {current:?}"
                )));
            }
            let next = expected_version.unwrap_or(0).saturating_add(1);
            let mut stored = state.clone();
            stored.store_version = next;
            map.insert(state.run_id.clone(), (next, stored));
            Ok(Self::claim(&state.run_id, next))
        })
    }

    fn save_versioned_with_events<'a>(
        &'a self,
        state: &'a AgentRunState,
        expected_version: Option<u64>,
        events: Vec<DurableAgentStreamEvent>,
    ) -> VersionedStoreFuture<'a, AgentRunClaim> {
        Box::pin(async move {
            let claim = AgentRunStore::save_versioned(self, state, expected_version).await?;
            let mut ev = self
                .events
                .lock()
                .map_err(|_| AgentContractError::Message("poison".into()))?;
            ev.entry(state.run_id.clone()).or_default().extend(events);
            Ok(claim)
        })
    }

    fn save_fenced<'a>(
        &'a self,
        state: &'a AgentRunState,
        expected_version: u64,
        fencing: FencingToken,
        events: Vec<DurableAgentStreamEvent>,
        effects: Vec<PendingEffect>,
    ) -> VersionedStoreFuture<'a, AgentRunClaim> {
        Box::pin(async move {
            {
                let tokens = self
                    .fencing
                    .lock()
                    .map_err(|_| AgentContractError::Message("poison".into()))?;
                let current = tokens.get(&state.run_id).copied().unwrap_or(0);
                if fencing.get() < current {
                    return Err(AgentContractError::Message("stale fencing token".into()));
                }
            }
            let claim = AgentRunStore::save_versioned_with_events(
                self,
                state,
                Some(expected_version),
                events,
            )
            .await?;
            let mut queue = self
                .effects
                .lock()
                .map_err(|_| AgentContractError::Message("poison".into()))?;
            queue
                .entry(state.run_id.clone())
                .or_default()
                .extend(effects);
            Ok(claim)
        })
    }

    fn delete<'a>(&'a self, run_id: &'a str) -> VersionedStoreFuture<'a, ()> {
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

impl crate::driver::EffectOutbox for MemoryAgentRunStore {
    fn claim_next_effect<'a>(
        &'a self,
        run_id: &'a str,
        fencing: FencingToken,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = AgentContractResult<Option<PendingEffect>>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            let tokens = self
                .fencing
                .lock()
                .map_err(|_| AgentContractError::Message("poison".into()))?;
            let current = tokens.get(run_id).copied().unwrap_or(0);
            if fencing.get() < current {
                return Err(AgentContractError::Message("stale fencing token".into()));
            }
            drop(tokens);
            let mut queue = self
                .effects
                .lock()
                .map_err(|_| AgentContractError::Message("poison".into()))?;
            let effects = queue.entry(run_id.to_string()).or_default();
            for effect in effects.iter_mut() {
                if effect.status == EffectStatus::Pending {
                    effect.status = EffectStatus::InFlight;
                    effect.attempts = effect.attempts.saturating_add(1);
                    return Ok(Some(effect.clone()));
                }
            }
            Ok(None)
        })
    }

    fn finish_effect<'a>(
        &'a self,
        run_id: &'a str,
        _fencing: FencingToken,
        effect_id: &'a str,
        status: EffectStatus,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = AgentContractResult<()>> + Send + 'a>>
    {
        Box::pin(async move {
            let mut queue = self
                .effects
                .lock()
                .map_err(|_| AgentContractError::Message("poison".into()))?;
            let effects = queue.entry(run_id.to_string()).or_default();
            let effect = effects.iter_mut().find(|e| e.effect_id == effect_id);
            match effect {
                Some(effect) => {
                    effect.status = status;
                    Ok(())
                }
                None => Err(AgentContractError::Message(format!(
                    "effect {effect_id} not found"
                ))),
            }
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

    fn meta_path_for(&self, run_id: &str) -> PathBuf {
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
        self.root.join(format!("{safe}.ver"))
    }

    fn effects_path_for(&self, run_id: &str) -> PathBuf {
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
        self.root.join(format!("{safe}.effects.json"))
    }

    fn load_effects(&self, run_id: &str) -> AgentContractResult<Vec<PendingEffect>> {
        let path = self.effects_path_for(run_id);
        if !path.exists() {
            return Ok(Vec::new());
        }
        let bytes = std::fs::read(&path).map_err(|e| AgentContractError::Message(e.to_string()))?;
        serde_json::from_slice(&bytes).map_err(|e| AgentContractError::Message(e.to_string()))
    }

    fn store_effects(&self, run_id: &str, effects: &[PendingEffect]) -> AgentContractResult<()> {
        let bytes =
            serde_json::to_vec(effects).map_err(|e| AgentContractError::Message(e.to_string()))?;
        std::fs::write(self.effects_path_for(run_id), bytes)
            .map_err(|e| AgentContractError::Message(e.to_string()))
    }
}

impl AgentRunStore for FileAgentRunStore {
    fn load_versioned<'a>(
        &'a self,
        run_id: &'a str,
    ) -> VersionedStoreFuture<'a, Option<(AgentRunClaim, AgentRunState)>> {
        Box::pin(async move {
            let path = self.path_for(run_id);
            if !path.exists() {
                return Ok(None);
            }
            let bytes =
                std::fs::read(&path).map_err(|e| AgentContractError::Message(e.to_string()))?;
            let state = AgentRunState::from_json(&bytes)?;
            let version = std::fs::read_to_string(self.meta_path_for(run_id))
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(state.store_version);
            Ok(Some((
                AgentRunClaim {
                    run_id: run_id.to_string(),
                    version,
                },
                state,
            )))
        })
    }

    fn save_versioned<'a>(
        &'a self,
        state: &'a AgentRunState,
        expected_version: Option<u64>,
    ) -> VersionedStoreFuture<'a, AgentRunClaim> {
        Box::pin(async move {
            let meta = self.meta_path_for(&state.run_id);
            let current = std::fs::read_to_string(&meta)
                .ok()
                .and_then(|s| s.parse().ok());
            if current != expected_version {
                return Err(AgentContractError::Message(format!(
                    "version conflict: expected {expected_version:?}, found {current:?}"
                )));
            }
            let next = expected_version.unwrap_or(0).saturating_add(1);
            let mut stored = state.clone();
            stored.store_version = next;
            let bytes = stored.to_json()?;
            std::fs::write(self.path_for(&state.run_id), bytes)
                .map_err(|e| AgentContractError::Message(e.to_string()))?;
            std::fs::write(&meta, next.to_string())
                .map_err(|e| AgentContractError::Message(e.to_string()))?;
            Ok(AgentRunClaim {
                run_id: state.run_id.clone(),
                version: next,
            })
        })
    }

    fn save_versioned_with_events<'a>(
        &'a self,
        state: &'a AgentRunState,
        expected_version: Option<u64>,
        _events: Vec<DurableAgentStreamEvent>,
    ) -> VersionedStoreFuture<'a, AgentRunClaim> {
        AgentRunStore::save_versioned(self, state, expected_version)
    }

    fn save_fenced<'a>(
        &'a self,
        state: &'a AgentRunState,
        expected_version: u64,
        _fencing: FencingToken,
        events: Vec<DurableAgentStreamEvent>,
        effects: Vec<PendingEffect>,
    ) -> VersionedStoreFuture<'a, AgentRunClaim> {
        Box::pin(async move {
            let claim = AgentRunStore::save_versioned_with_events(
                self,
                state,
                Some(expected_version),
                events,
            )
            .await?;
            if !effects.is_empty() {
                let mut queue = self.load_effects(&state.run_id)?;
                queue.extend(effects);
                self.store_effects(&state.run_id, &queue)?;
            }
            Ok(claim)
        })
    }

    fn delete<'a>(&'a self, run_id: &'a str) -> VersionedStoreFuture<'a, ()> {
        Box::pin(async move {
            let path = self.path_for(run_id);
            if path.exists() {
                std::fs::remove_file(&path)
                    .map_err(|e| AgentContractError::Message(e.to_string()))?;
            }
            let meta = self.meta_path_for(run_id);
            if meta.exists() {
                let _ = std::fs::remove_file(meta);
            }
            Ok(())
        })
    }
}

impl FileAgentRunStore {
    pub fn root(&self) -> &Path {
        &self.root
    }
}

impl crate::driver::EffectOutbox for FileAgentRunStore {
    fn claim_next_effect<'a>(
        &'a self,
        run_id: &'a str,
        _fencing: FencingToken,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = AgentContractResult<Option<PendingEffect>>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            let mut queue = self.load_effects(run_id)?;
            for effect in queue.iter_mut() {
                if effect.status == EffectStatus::Pending {
                    effect.status = EffectStatus::InFlight;
                    effect.attempts = effect.attempts.saturating_add(1);
                    let claimed = effect.clone();
                    self.store_effects(run_id, &queue)?;
                    return Ok(Some(claimed));
                }
            }
            Ok(None)
        })
    }

    fn finish_effect<'a>(
        &'a self,
        run_id: &'a str,
        _fencing: FencingToken,
        effect_id: &'a str,
        status: EffectStatus,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = AgentContractResult<()>> + Send + 'a>>
    {
        Box::pin(async move {
            let mut queue = self.load_effects(run_id)?;
            let Some(effect) = queue.iter_mut().find(|e| e.effect_id == effect_id) else {
                return Err(AgentContractError::Message(format!(
                    "effect {effect_id} not found"
                )));
            };
            effect.status = status;
            self.store_effects(run_id, &queue)
        })
    }
}

use forge_contracts::agent::{ModelGateway, ModelRequest, ModelTurnEvent};
use futures_util::stream::Stream;
use std::pin::Pin;

pub type ModelTurnStream<'a> =
    Pin<Box<dyn Stream<Item = AgentContractResult<ModelTurnEvent>> + Send + 'a>>;

/// Streaming extension of [`ModelGateway`] for durable multi-turn drivers.
pub trait StreamingModelGateway: ModelGateway {
    fn stream_complete<'a>(&'a self, request: &'a ModelRequest) -> ModelTurnStream<'a>;
}
