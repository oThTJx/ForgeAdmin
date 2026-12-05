//! Admin / retention surface over [`RunStore`].

use forge_contracts::run::{RunError, RunId, RunStore};

/// Lifecycle helpers used by retention and ops. Not part of the create/load/CAS
/// core contract so product runners stay thin.
pub trait RunLifecycleStore: RunStore {
    fn list_ids(&self) -> Vec<RunId>;
    fn delete(&self, id: &RunId) -> Result<(), RunError>;
    fn completed_at(&self, id: &RunId) -> Option<u64>;
}
