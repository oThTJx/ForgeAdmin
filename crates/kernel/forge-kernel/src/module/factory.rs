//! Link-time Module factory registry (inventory).
//!
//! Hosts look up compiled modules by id; Module crates submit one entry each via
//! [`forge_module_registration!`]. The Kernel never depends on Module crates.

use super::descriptor::ModuleDescriptor;
use super::error::{ModuleError, ModuleResult};
use super::Module;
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

/// One compiled Module: descriptor + factory, registered at link time.
pub struct ModuleRegistrationEntry {
    pub id: &'static str,
    pub descriptor: fn() -> ModuleDescriptor,
    pub build: fn(&ModuleBuildContext) -> ModuleResult<Arc<dyn Module>>,
}

inventory::collect!(ModuleRegistrationEntry);

/// Look up a Module that was compiled into this binary.
pub fn compiled(id: &str) -> Option<&'static ModuleRegistrationEntry> {
    inventory::iter::<ModuleRegistrationEntry>().find(|e| e.id == id)
}

/// Sorted ids of every Module submitted into this binary.
pub fn compiled_ids() -> Vec<&'static str> {
    let mut ids: Vec<&'static str> = inventory::iter::<ModuleRegistrationEntry>()
        .map(|e| e.id)
        .collect();
    ids.sort_unstable();
    ids
}

/// Submit a Module registration from a Module crate (re-exports `inventory`).
#[macro_export]
macro_rules! forge_module_registration {
    ($id:expr, $descriptor:expr, $build:expr) => {
        const _: () = {
            $crate::inventory::submit! {
                $crate::module::ModuleRegistrationEntry {
                    id: $id,
                    descriptor: $descriptor,
                    build: $build,
                }
            }
        };
    };
}
