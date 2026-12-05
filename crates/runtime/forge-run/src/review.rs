//! Human review checkpoint for durable runs (Plan 5 Task 5).

use std::collections::HashMap;
use std::sync::Mutex;

use forge_contracts::run::{RunError, RunId, RunStatus, RunStore};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewItem {
    pub run_id: RunId,
    pub step: String,
    pub proposed_artifact: Value,
    pub assignee_scope: String,
}

#[derive(Debug, thiserror::Error, Clone, PartialEq, Eq)]
pub enum ReviewError {
    #[error(transparent)]
    Store(#[from] RunError),
    #[error("not found")]
    NotFound,
    #[error("already decided")]
    AlreadyDecided,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Decision {
    Approved,
    Rejected,
}

/// In-memory review queue. Approve/reject CAS on WaitingReview.
pub struct ReviewQueue {
    items: Mutex<HashMap<String, ReviewItem>>,
    decisions: Mutex<HashMap<String, Decision>>,
}

impl ReviewQueue {
    pub fn new() -> Self {
        Self {
            items: Mutex::new(HashMap::new()),
            decisions: Mutex::new(HashMap::new()),
        }
    }

    pub fn enqueue(&self, item: ReviewItem) {
        self.items
            .lock()
            .expect("poison")
            .insert(item.run_id.0.clone(), item);
    }

    pub fn get(&self, run_id: &RunId) -> Option<ReviewItem> {
        self.items.lock().expect("poison").get(&run_id.0).cloned()
    }

    /// Pause a running run at review. Idempotent enqueue.
    pub fn request_review(
        &self,
        store: &dyn RunStore,
        item: ReviewItem,
    ) -> Result<(), ReviewError> {
        store.transition(&item.run_id, RunStatus::Running, RunStatus::WaitingReview)?;
        self.enqueue(item);
        Ok(())
    }

    /// Approve once: WaitingReview → Running. Duplicate approve is a no-op.
    pub fn approve(&self, store: &dyn RunStore, run_id: &RunId) -> Result<RunStatus, ReviewError> {
        if self.items.lock().expect("poison").get(&run_id.0).is_none() {
            return Err(ReviewError::NotFound);
        }
        {
            let mut decisions = self.decisions.lock().expect("poison");
            if let Some(Decision::Approved) = decisions.get(&run_id.0) {
                return Ok(store.load(run_id)?.status);
            }
            if let Some(Decision::Rejected) = decisions.get(&run_id.0) {
                return Err(ReviewError::AlreadyDecided);
            }
            decisions.insert(run_id.0.clone(), Decision::Approved);
        }
        let run = store.load(run_id)?;
        if run.status == RunStatus::WaitingReview {
            store.transition(run_id, RunStatus::WaitingReview, RunStatus::Running)?;
        }
        Ok(store.load(run_id)?.status)
    }

    /// Reject: WaitingReview → Failed. Duplicate reject is a no-op.
    pub fn reject(
        &self,
        store: &dyn RunStore,
        run_id: &RunId,
        reason: impl Into<String>,
    ) -> Result<RunStatus, ReviewError> {
        if self.items.lock().expect("poison").get(&run_id.0).is_none() {
            return Err(ReviewError::NotFound);
        }
        {
            let mut decisions = self.decisions.lock().expect("poison");
            if let Some(Decision::Rejected) = decisions.get(&run_id.0) {
                return Ok(store.load(run_id)?.status);
            }
            if let Some(Decision::Approved) = decisions.get(&run_id.0) {
                return Err(ReviewError::AlreadyDecided);
            }
            decisions.insert(run_id.0.clone(), Decision::Rejected);
        }
        let reason = reason.into();
        let run = store.load(run_id)?;
        if run.status == RunStatus::WaitingReview {
            store.transition(run_id, RunStatus::WaitingReview, RunStatus::Failed)?;
            store.checkpoint(
                run_id,
                run.current_step,
                serde_json::json!({"rejected": reason}),
            )?;
        }
        Ok(store.load(run_id)?.status)
    }
}

impl Default for ReviewQueue {
    fn default() -> Self {
        Self::new()
    }
}
