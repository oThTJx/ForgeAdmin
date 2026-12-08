//! Typed startup service bag passed to explicit Module build functions.

use super::error::{ModuleError, ModuleResult};
use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::Arc;

/// Typed service bag for Module factories (separate from the request DI graph).
#[derive(Default)]
pub struct ServiceBag {
    entries: HashMap<TypeId, Arc<dyn Any + Send + Sync>>,
}

impl ServiceBag {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert<T: Send + Sync + 'static>(&mut self, value: Arc<T>) {
        self.entries.insert(TypeId::of::<T>(), value);
    }

    pub fn get<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.entries
            .get(&TypeId::of::<T>())
            .and_then(|v| v.clone().downcast::<T>().ok())
    }
}
/// Context passed to Module factory `build` fns.
#[derive(Clone)]
pub struct ModuleBuildContext {
    services: Arc<ServiceBag>,
}

impl ModuleBuildContext {
    pub fn new(services: Arc<ServiceBag>) -> Self {
        Self { services }
    }

    pub fn require<T: Send + Sync + 'static>(&self) -> ModuleResult<Arc<T>> {
        self.services
            .get::<T>()
            .ok_or(ModuleError::MissingService(std::any::type_name::<T>()))
    }
}
