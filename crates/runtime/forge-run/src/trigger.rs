//! Run triggers with deduplication (Plan 5 Task 6).

use std::sync::Arc;

use forge_contracts::run::{NewRun, RunError, RunId, RunStore};
use forge_kernel::core::{Identity, TenantId};
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct TriggerRequest {
    pub kind: String,
    pub input: Value,
    pub dedupe_key: Option<String>,
    pub created_by: Identity,
    pub tenant: Option<TenantId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggerResult {
    pub run_id: RunId,
    pub created: bool,
}

#[derive(Debug, thiserror::Error, Clone, PartialEq, Eq)]
pub enum TriggerError {
    #[error(transparent)]
    Store(#[from] RunError),
    #[error("forbidden")]
    Forbidden,
    #[error("disabled")]
    Disabled,
    #[error("invalid: {0}")]
    Invalid(String),
}

pub trait DedupeIndex: Send + Sync {
    fn get(&self, key: &str) -> Option<RunId>;
    fn put(&self, key: &str, id: &RunId);
}

#[derive(Debug, Default)]
pub struct MemoryDedupe {
    inner: std::sync::Mutex<std::collections::HashMap<String, String>>,
}

#[cfg(feature = "postgres")]
pub struct PgDedupe {
    pool: sqlx::PgPool,
}

#[cfg(feature = "postgres")]
impl PgDedupe {
    pub fn new(db: &forge_data_postgres::PgDatabase) -> Self {
        Self {
            pool: db.pool().clone(),
        }
    }
}

#[cfg(feature = "postgres")]
impl DedupeIndex for PgDedupe {
    fn get(&self, key: &str) -> Option<RunId> {
        block_on(async {
            sqlx::query_as::<_, (String,)>("SELECT id FROM agent_run WHERE idempotency_key = $1")
                .bind(key)
                .fetch_optional(&self.pool)
                .await
                .ok()
                .flatten()
                .map(|(id,)| RunId(id))
        })
    }

    fn put(&self, _key: &str, _id: &RunId) {
        // `RunStore::create` persists the idempotency key atomically.
    }
}

#[cfg(feature = "postgres")]
fn block_on<T>(fut: impl std::future::Future<Output = T>) -> T {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => tokio::task::block_in_place(|| handle.block_on(fut)),
        Err(_) => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("dedupe runtime")
            .block_on(fut),
    }
}

impl MemoryDedupe {
    pub fn new() -> Self {
        Self::default()
    }
}

impl DedupeIndex for MemoryDedupe {
    fn get(&self, key: &str) -> Option<RunId> {
        self.inner
            .lock()
            .expect("poison")
            .get(key)
            .map(|s| RunId(s.clone()))
    }

    fn put(&self, key: &str, id: &RunId) {
        self.inner
            .lock()
            .expect("poison")
            .insert(key.to_string(), id.0.clone());
    }
}

/// Starts runs via API/event/cron with optional per-kind dedupe keys.
pub struct RunTrigger {
    store: Arc<dyn RunStore>,
    dedupe: Arc<dyn DedupeIndex>,
    enabled: bool,
}

impl RunTrigger {
    pub fn new(store: Arc<dyn RunStore>, dedupe: Arc<dyn DedupeIndex>, enabled: bool) -> Self {
        Self {
            store,
            dedupe,
            enabled,
        }
    }

    pub fn trigger(&self, req: TriggerRequest) -> Result<TriggerResult, TriggerError> {
        if !self.enabled {
            return Err(TriggerError::Disabled);
        }
        if req.kind.trim().is_empty() {
            return Err(TriggerError::Invalid("kind required".into()));
        }
        let key = req.dedupe_key.as_ref().map(|k| format!("{}:{k}", req.kind));
        if let Some(ref k) = key {
            if let Some(existing) = self.dedupe.get(k) {
                return Ok(TriggerResult {
                    run_id: existing,
                    created: false,
                });
            }
        }
        let id = self.store.create(NewRun {
            kind: req.kind,
            input: req.input,
            created_by: req.created_by,
            tenant: req.tenant,
            idempotency_key: key.clone(),
        })?;
        if let Some(k) = key {
            self.dedupe.put(&k, &id);
        }
        Ok(TriggerResult {
            run_id: id,
            created: true,
        })
    }
}
