//! Controllable clock for deterministic tests.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Shared fake clock. Clone shares the same instant.
#[derive(Debug, Clone)]
pub struct TestClock {
    inner: Arc<AtomicU64>,
}

impl TestClock {
    /// Fixed wall-clock starting at `at`.
    pub fn fixed(at: SystemTime) -> Self {
        let millis = at
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        Self {
            inner: Arc::new(AtomicU64::new(millis)),
        }
    }

    /// Convenience: fixed at the Unix epoch.
    pub fn epoch() -> Self {
        Self::fixed(UNIX_EPOCH)
    }

    pub fn now(&self) -> SystemTime {
        let millis = self.inner.load(Ordering::SeqCst);
        UNIX_EPOCH + Duration::from_millis(millis)
    }

    pub fn advance(&self, by: Duration) {
        let add = by.as_millis() as u64;
        self.inner.fetch_add(add, Ordering::SeqCst);
    }

    pub fn set(&self, at: SystemTime) {
        let millis = at
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        self.inner.store(millis, Ordering::SeqCst);
    }
}
