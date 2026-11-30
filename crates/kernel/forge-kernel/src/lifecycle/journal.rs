use super::error::{LifecycleError, LifecycleResult};
use std::future::Future;
use std::pin::Pin;

pub type ResourceName = String;

type ShutdownFut = Pin<Box<dyn Future<Output = LifecycleResult<()>> + Send>>;
type ShutdownAction = Box<dyn FnOnce() -> ShutdownFut + Send>;

struct RegisteredResource {
    name: ResourceName,
    shutdown: ShutdownAction,
}

/// Tracks resources created during startup for reverse-order async cleanup.
#[derive(Default)]
pub struct ResourceJournal {
    resources: Vec<RegisteredResource>,
}

impl ResourceJournal {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register<F, Fut>(&mut self, name: impl Into<String>, shutdown: F)
    where
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = LifecycleResult<()>> + Send + 'static,
    {
        self.resources.push(RegisteredResource {
            name: name.into(),
            shutdown: Box::new(move || Box::pin(shutdown())),
        });
    }

    pub fn len(&self) -> usize {
        self.resources.len()
    }

    pub fn is_empty(&self) -> bool {
        self.resources.is_empty()
    }

    /// Release in reverse registration order. Continues on individual failures.
    /// Returns `(successfully_released, errors)`.
    pub async fn release_all(&mut self) -> (usize, Vec<LifecycleError>) {
        let mut released = 0usize;
        let mut errors = Vec::new();
        while let Some(res) = self.resources.pop() {
            match (res.shutdown)().await {
                Ok(()) => released += 1,
                Err(e) => errors.push(LifecycleError::ResourceShutdown {
                    name: res.name,
                    message: e.to_string(),
                }),
            }
        }
        (released, errors)
    }
}
