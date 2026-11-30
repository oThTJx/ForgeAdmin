use super::error::{ModuleError, ModuleResult};
use std::any::{Any, TypeId};
use std::collections::HashMap;

/// Type-erased contribution bag. Capability crates store their own types here;
/// forge-module never names Web/Admin/Agent contribution structs (ADR-004).
#[derive(Default)]
pub struct ContributionRegistry {
    items: HashMap<TypeId, Box<dyn Any + Send + Sync>>,
    frozen: bool,
}

impl ContributionRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn freeze(&mut self) {
        self.frozen = true;
    }

    pub fn is_frozen(&self) -> bool {
        self.frozen
    }

    pub fn insert<T: Send + Sync + 'static>(&mut self, value: T) -> ModuleResult<()> {
        if self.frozen {
            return Err(ModuleError::Frozen);
        }
        let id = TypeId::of::<T>();
        if self.items.contains_key(&id) {
            return Err(ModuleError::DuplicateContribution(
                std::any::type_name::<T>(),
            ));
        }
        self.items.insert(id, Box::new(value));
        Ok(())
    }

    /// Merge-friendly insert: if absent, insert; if present, return existing for caller merge.
    pub fn get_mut<T: Send + Sync + 'static>(&mut self) -> Option<&mut T> {
        self.items
            .get_mut(&TypeId::of::<T>())
            .and_then(|b| b.downcast_mut::<T>())
    }

    pub fn take<T: Send + Sync + 'static>(&mut self) -> Option<T> {
        self.items
            .remove(&TypeId::of::<T>())
            .and_then(|b| b.downcast::<T>().ok().map(|b| *b))
    }

    pub fn get<T: Send + Sync + 'static>(&self) -> Option<&T> {
        self.items
            .get(&TypeId::of::<T>())
            .and_then(|b| b.downcast_ref::<T>())
    }
}
