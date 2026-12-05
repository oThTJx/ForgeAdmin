use super::contribution::ContributionRegistry;
use super::error::ModuleResult;
use super::hook::HookSet;
use crate::di::ContainerBuilder;

/// Core registration surface: DI + typed contributions (ADR-004 / ADR-021).
pub struct ModuleRegistrar<'a> {
    pub(crate) services: &'a mut ContainerBuilder,
    pub(crate) contributions: &'a mut ContributionRegistry,
}

impl<'a> ModuleRegistrar<'a> {
    pub fn services(&mut self) -> &mut ContainerBuilder {
        self.services
    }

    pub fn contribute<T: Send + Sync + 'static>(&mut self, value: T) -> ModuleResult<()> {
        self.contributions.insert(value)
    }

    /// Contribute a value that may merge with an existing contribution of the same type.
    pub fn contribute_merge<T, F>(&mut self, value: T, merge: F) -> ModuleResult<()>
    where
        T: Send + Sync + 'static,
        F: FnOnce(&mut T, T),
    {
        self.contributions.insert_or_merge(value, merge)
    }

    /// Register a pure hook item into a merged [`HookSet`] contribution.
    ///
    /// `add_hook::<Arc<dyn Trait>>(impl)` yields `HookSet<Arc<dyn Trait>>`.
    pub fn add_hook<T: Send + Sync + 'static>(&mut self, item: T) -> ModuleResult<()> {
        self.contributions
            .insert_or_merge(HookSet::new(item), |existing, incoming| {
                existing.merge(incoming);
            })
    }

    pub fn contributions(&mut self) -> &mut ContributionRegistry {
        self.contributions
    }
}
