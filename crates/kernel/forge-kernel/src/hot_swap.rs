//! Interior-mutable holder for process-wide drivers (email/SMS/store).
//!
//! DI still binds one [`Arc<HotSwap<T>>`] at `finish()`; callers replace the
//! inner implementation after admin config saves without unsealing the container.

use std::sync::{Arc, RwLock};

/// Wire-once facade around a replaceable `Arc<T>`.
#[derive(Debug)]
pub struct HotSwap<T: ?Sized> {
    inner: RwLock<Arc<T>>,
}

impl<T: ?Sized> HotSwap<T> {
    pub fn new(initial: Arc<T>) -> Self {
        Self {
            inner: RwLock::new(initial),
        }
    }

    pub fn get(&self) -> Arc<T> {
        self.inner
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn replace(&self, next: Arc<T>) {
        *self.inner.write().unwrap_or_else(|e| e.into_inner()) = next;
    }
}

impl<T: ?Sized> HotSwap<T> {
    pub fn shared(initial: Arc<T>) -> Arc<Self> {
        Arc::new(Self::new(initial))
    }
}
