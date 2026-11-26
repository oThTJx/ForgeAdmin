use crate::error::{DiError, DiResult};
use crate::holder::ErasedInstance;
use crate::key::ServiceKey;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::OnceCell;

pub(crate) struct ScopeState {
    closed: AtomicBool,
    cells: Mutex<HashMap<ServiceKey, Arc<OnceCell<ErasedInstance>>>>,
    parent: Option<Arc<ScopeState>>,
}

impl ScopeState {
    pub(crate) fn new() -> Self {
        Self {
            closed: AtomicBool::new(false),
            cells: Mutex::new(HashMap::new()),
            parent: None,
        }
    }

    pub(crate) fn child(parent: Arc<ScopeState>) -> Self {
        Self {
            closed: AtomicBool::new(false),
            cells: Mutex::new(HashMap::new()),
            parent: Some(parent),
        }
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    pub(crate) fn cell_for(&self, key: &ServiceKey) -> DiResult<Arc<OnceCell<ErasedInstance>>> {
        if self.is_closed() {
            return Err(DiError::ScopeClosed);
        }
        let mut guard = self.cells.lock().expect("scope cells poisoned");
        Ok(guard
            .entry(key.clone())
            .or_insert_with(|| Arc::new(OnceCell::new()))
            .clone())
    }

    pub(crate) fn close(&self) {
        // Idempotent.
        if self
            .closed
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let mut guard = self.cells.lock().expect("scope cells poisoned");
        guard.clear();
    }
}

/// Request / job / agent-run boundary for scoped instances.
#[derive(Clone)]
pub struct Scope {
    pub(crate) inner: Arc<ScopeState>,
}

impl Scope {
    pub fn close(&self) {
        self.inner.close();
    }

    pub fn is_closed(&self) -> bool {
        self.inner.is_closed()
    }

    /// Nested scope: closing child does not close parent (KERNEL-MVP #10).
    pub fn create_child(&self) -> DiResult<Scope> {
        if self.is_closed() {
            return Err(DiError::ScopeClosed);
        }
        Ok(Scope {
            inner: Arc::new(ScopeState::child(self.inner.clone())),
        })
    }

    pub fn parent_alive(&self) -> bool {
        match &self.inner.parent {
            Some(p) => !p.is_closed(),
            None => true,
        }
    }
}
