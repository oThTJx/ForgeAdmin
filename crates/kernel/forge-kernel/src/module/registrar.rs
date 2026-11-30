use super::contribution::ContributionRegistry;
use super::error::ModuleResult;
use crate::di::ContainerBuilder;

/// Core registration surface: DI + typed contributions (ADR-004).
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

    pub fn contributions(&mut self) -> &mut ContributionRegistry {
        self.contributions
    }
}
