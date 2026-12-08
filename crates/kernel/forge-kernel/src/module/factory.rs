//! Explicit Module factory metadata.
//!
//! Module crates expose descriptor/build functions through
//! [`forge_module_registration!`]. The Profile host owns the feature-gated map
//! from Module id to those functions; the Kernel never depends on Module crates.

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

#[macro_export]
macro_rules! forge_module_registration {
    ($id:expr, $descriptor:expr, $build:expr) => {
        #[doc(hidden)]
        pub mod __forge_module_registration {
            use super::*;

            pub fn descriptor() -> $crate::module::ModuleDescriptor {
                $descriptor()
            }

            pub fn build(
                ctx: &$crate::module::ModuleBuildContext,
            ) -> $crate::module::ModuleResult<
                std::sync::Arc<dyn $crate::module::Module>,
            > {
                let build: fn(
                    &$crate::module::ModuleBuildContext,
                ) -> $crate::module::ModuleResult<
                    std::sync::Arc<dyn $crate::module::Module>,
                > = $build;
                build(ctx)
            }
        }
    };
}
