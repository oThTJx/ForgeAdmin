use super::error::{ModuleError, ModuleResult};
use std::any::{Any, TypeId};
use std::collections::HashMap;

/// Type-erased contribution bag. Domain crates store their own contribution types;
/// forge-kernel never names Web/Admin/Agent structs (ADR-004 / ADR-021).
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

    /// Insert `value` or merge into an existing contribution via `merge`.
    pub fn insert_or_merge<T, F>(&mut self, value: T, merge: F) -> ModuleResult<()>
    where
        T: Send + Sync + 'static,
        F: FnOnce(&mut T, T),
    {
        if self.frozen {
            return Err(ModuleError::Frozen);
        }
        if let Some(existing) = self.get_mut::<T>() {
            merge(existing, value);
            Ok(())
        } else {
            self.insert(value)
        }
    }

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

    /// Fail closed when the contribution type was never inserted.
    ///
    /// An inserted-but-empty value (e.g. empty menu seeds) is success — that is
    /// distinct from [`ModuleError::MissingContribution`].
    pub fn take_required<T: Send + Sync + 'static>(
        &mut self,
        slot: &'static str,
    ) -> ModuleResult<T> {
        self.take::<T>().ok_or(ModuleError::MissingContribution {
            slot,
            type_name: std::any::type_name::<T>(),
        })
    }

    pub fn get<T: Send + Sync + 'static>(&self) -> Option<&T> {
        self.items
            .get(&TypeId::of::<T>())
            .and_then(|b| b.downcast_ref::<T>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Default)]
    struct EmptyBatch {
        items: Vec<u8>,
    }

    #[test]
    fn take_required_distinguishes_missing_from_empty() {
        let mut bag = ContributionRegistry::new();
        let err = bag
            .take_required::<EmptyBatch>("demo.batch")
            .expect_err("missing");
        assert!(matches!(
            err,
            ModuleError::MissingContribution {
                slot: "demo.batch",
                ..
            }
        ));

        bag.insert(EmptyBatch::default()).expect("insert empty");
        let got = bag
            .take_required::<EmptyBatch>("demo.batch")
            .expect("empty is present");
        assert!(got.items.is_empty());
    }
}
