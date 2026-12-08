use super::error::{DiError, DiResult};
use super::holder::{self, ErasedInstance};
use super::key::{Qualifier, ServiceKey};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Mutable service registry used during module assembly.
///
/// Production services are singletons. Construct them eagerly so registration
/// failures are startup failures, not first-request failures.
pub struct ContainerBuilder {
    entries: HashMap<ServiceKey, ErasedInstance>,
}

impl ContainerBuilder {
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
        }
    }

    pub fn singleton<T>(&mut self, factory: impl FnOnce() -> DiResult<T>) -> DiResult<()>
    where
        T: Send + Sync + 'static,
    {
        self.insert_arc(ServiceKey::of::<T>(), Arc::new(factory()?))
    }

    /// Register `Arc<dyn Trait>` under the trait's `TypeId`.
    pub fn bind<T>(&mut self, factory: impl FnOnce() -> DiResult<Arc<T>>) -> DiResult<()>
    where
        T: ?Sized + Send + Sync + 'static,
    {
        self.insert_arc(ServiceKey::of::<T>(), factory()?)
    }

    pub fn bind_named<T>(
        &mut self,
        qualifier: impl Into<Qualifier>,
        factory: impl FnOnce() -> DiResult<Arc<T>>,
    ) -> DiResult<()>
    where
        T: ?Sized + Send + Sync + 'static,
    {
        self.insert_arc(ServiceKey::qualified::<T>(qualifier.into()), factory()?)
    }

    fn insert_arc<T>(&mut self, key: ServiceKey, value: Arc<T>) -> DiResult<()>
    where
        T: ?Sized + Send + Sync + 'static,
    {
        if self.entries.contains_key(&key) {
            return Err(DiError::DuplicateRegistration(key));
        }
        self.entries.insert(key, holder::erase(value));
        Ok(())
    }

    pub fn build(self) -> DiResult<Container> {
        Ok(Container {
            entries: Arc::new(self.entries),
            shut_down: Arc::new(AtomicBool::new(false)),
        })
    }
}

impl Default for ContainerBuilder {
    fn default() -> Self {
        Self::new()
    }
}

/// Immutable singleton registry after module assembly.
#[derive(Clone)]
pub struct Container {
    entries: Arc<HashMap<ServiceKey, ErasedInstance>>,
    shut_down: Arc<AtomicBool>,
}

impl Container {
    pub fn shut_down(&self) {
        self.shut_down.store(true, Ordering::Release);
    }

    pub fn is_shut_down(&self) -> bool {
        self.shut_down.load(Ordering::Acquire)
    }

    pub fn resolve<T: ?Sized + Send + Sync + 'static>(&self) -> DiResult<Arc<T>> {
        self.resolve_key(&ServiceKey::of::<T>())
    }

    pub fn resolve_named<T: ?Sized + Send + Sync + 'static>(
        &self,
        qualifier: &str,
    ) -> DiResult<Arc<T>> {
        self.resolve_key(&ServiceKey::qualified::<T>(qualifier.to_string()))
    }

    fn resolve_key<T: ?Sized + Send + Sync + 'static>(&self, key: &ServiceKey) -> DiResult<Arc<T>> {
        if self.shut_down.load(Ordering::Acquire) {
            return Err(DiError::ShutDown);
        }
        let value = self
            .entries
            .get(key)
            .ok_or_else(|| DiError::NotRegistered(key.clone()))?;
        holder::restore::<T>(value.clone(), key)
    }
}
