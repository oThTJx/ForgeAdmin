use super::error::{DiError, DiResult};
use super::graph::{self, GraphNode};
use super::holder::{self, ErasedInstance};
use super::key::{Qualifier, ServiceKey};
use super::lifetime::ServiceLifetime;
use super::scope::{Scope, ScopeState};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::OnceCell;

type SyncFactory = Arc<dyn Fn() -> DiResult<ErasedInstance> + Send + Sync>;

struct ServiceEntry {
    key: ServiceKey,
    lifetime: ServiceLifetime,
    deps: Vec<ServiceKey>,
    factory: SyncFactory,
    singleton: OnceCell<ErasedInstance>,
}

/// Mutable registry used before [`ContainerBuilder::build`].
pub struct ContainerBuilder {
    entries: HashMap<ServiceKey, ServiceEntry>,
}

impl ContainerBuilder {
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
        }
    }

    pub fn singleton<T>(
        &mut self,
        factory: impl Fn() -> DiResult<T> + Send + Sync + 'static,
    ) -> DiResult<()>
    where
        T: Send + Sync + 'static,
    {
        self.register_arc::<T>(ServiceLifetime::Singleton, None, move || {
            Ok(Arc::new(factory()?))
        })
    }

    pub fn scoped<T>(
        &mut self,
        factory: impl Fn() -> DiResult<T> + Send + Sync + 'static,
    ) -> DiResult<()>
    where
        T: Send + Sync + 'static,
    {
        self.register_arc::<T>(ServiceLifetime::Scoped, None, move || {
            Ok(Arc::new(factory()?))
        })
    }

    pub fn transient<T>(
        &mut self,
        factory: impl Fn() -> DiResult<T> + Send + Sync + 'static,
    ) -> DiResult<()>
    where
        T: Send + Sync + 'static,
    {
        self.register_arc::<T>(ServiceLifetime::Transient, None, move || {
            Ok(Arc::new(factory()?))
        })
    }

    /// Register `Arc<dyn Trait>` under the trait's `TypeId`.
    ///
    /// Example: `Ok(Arc::new(Redis) as Arc<dyn Cache>)`.
    pub fn bind<T>(
        &mut self,
        factory: impl Fn() -> DiResult<Arc<T>> + Send + Sync + 'static,
    ) -> DiResult<()>
    where
        T: ?Sized + Send + Sync + 'static,
    {
        self.register_arc::<T>(ServiceLifetime::Singleton, None, factory)
    }

    pub fn bind_named<T>(
        &mut self,
        qualifier: impl Into<Qualifier>,
        factory: impl Fn() -> DiResult<Arc<T>> + Send + Sync + 'static,
    ) -> DiResult<()>
    where
        T: ?Sized + Send + Sync + 'static,
    {
        self.register_arc::<T>(ServiceLifetime::Singleton, Some(qualifier.into()), factory)
    }

    pub fn bind_scoped<T>(
        &mut self,
        factory: impl Fn() -> DiResult<Arc<T>> + Send + Sync + 'static,
    ) -> DiResult<()>
    where
        T: ?Sized + Send + Sync + 'static,
    {
        self.register_arc::<T>(ServiceLifetime::Scoped, None, factory)
    }

    pub fn depend<Consumer: ?Sized + 'static, Dependency: ?Sized + 'static>(
        &mut self,
    ) -> DiResult<()> {
        self.depend_keys(ServiceKey::of::<Consumer>(), ServiceKey::of::<Dependency>())
    }

    pub fn depend_keys(&mut self, consumer: ServiceKey, dependency: ServiceKey) -> DiResult<()> {
        let entry = self
            .entries
            .get_mut(&consumer)
            .ok_or_else(|| DiError::NotRegistered(consumer.clone()))?;
        if !entry.deps.iter().any(|d| d == &dependency) {
            entry.deps.push(dependency);
        }
        Ok(())
    }

    fn register_arc<T>(
        &mut self,
        lifetime: ServiceLifetime,
        qualifier: Option<Qualifier>,
        factory: impl Fn() -> DiResult<Arc<T>> + Send + Sync + 'static,
    ) -> DiResult<()>
    where
        T: ?Sized + Send + Sync + 'static,
    {
        let key = match &qualifier {
            Some(q) => ServiceKey::qualified::<T>(q.clone()),
            None => ServiceKey::of::<T>(),
        };
        if self.entries.contains_key(&key) {
            return Err(DiError::DuplicateRegistration(key));
        }
        let factory: SyncFactory = Arc::new(move || Ok(holder::erase(factory()?)));
        self.entries.insert(
            key.clone(),
            ServiceEntry {
                key,
                lifetime,
                deps: Vec::new(),
                factory,
                singleton: OnceCell::new(),
            },
        );
        Ok(())
    }

    pub fn build(self) -> DiResult<Container> {
        let nodes: Vec<GraphNode> = self
            .entries
            .values()
            .map(|e| GraphNode {
                key: e.key.clone(),
                lifetime: e.lifetime,
                deps: e.deps.clone(),
            })
            .collect();
        graph::validate(&nodes)?;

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

/// Immutable service container after build.
#[derive(Clone)]
pub struct Container {
    entries: Arc<HashMap<ServiceKey, ServiceEntry>>,
    shut_down: Arc<AtomicBool>,
}

impl Container {
    pub fn create_scope(&self) -> DiResult<Scope> {
        if self.shut_down.load(Ordering::Acquire) {
            return Err(DiError::ShutDown);
        }
        Ok(Scope {
            inner: Arc::new(ScopeState::new()),
        })
    }

    /// Nested scope under `parent`; child close must not close parent.
    pub fn create_child_scope(&self, parent: &Scope) -> DiResult<Scope> {
        if self.shut_down.load(Ordering::Acquire) {
            return Err(DiError::ShutDown);
        }
        parent.create_child()
    }

    pub fn shut_down(&self) {
        self.shut_down.store(true, Ordering::Release);
    }

    pub fn is_shut_down(&self) -> bool {
        self.shut_down.load(Ordering::Acquire)
    }

    pub async fn resolve<T: ?Sized + Send + Sync + 'static>(&self) -> DiResult<Arc<T>> {
        self.resolve_key(&ServiceKey::of::<T>(), None).await
    }

    pub async fn resolve_named<T: ?Sized + Send + Sync + 'static>(
        &self,
        qualifier: &str,
    ) -> DiResult<Arc<T>> {
        self.resolve_key(&ServiceKey::qualified::<T>(qualifier.to_string()), None)
            .await
    }

    pub async fn resolve_in<T: ?Sized + Send + Sync + 'static>(
        &self,
        scope: &Scope,
    ) -> DiResult<Arc<T>> {
        self.resolve_key(&ServiceKey::of::<T>(), Some(scope)).await
    }

    async fn resolve_key<T: ?Sized + Send + Sync + 'static>(
        &self,
        key: &ServiceKey,
        scope: Option<&Scope>,
    ) -> DiResult<Arc<T>> {
        if self.shut_down.load(Ordering::Acquire) {
            return Err(DiError::ShutDown);
        }
        let entry = self
            .entries
            .get(key)
            .ok_or_else(|| DiError::NotRegistered(key.clone()))?;

        let erased = match entry.lifetime {
            ServiceLifetime::Singleton => self.get_or_init_singleton(entry).await?,
            ServiceLifetime::Scoped => {
                let scope = scope.ok_or_else(|| DiError::ScopeRequired(key.clone()))?;
                self.get_or_init_scoped(entry, scope).await?
            }
            ServiceLifetime::Transient => (entry.factory)().map_err(|e| DiError::Factory {
                service: key.clone(),
                message: e.to_string(),
            })?,
        };

        holder::restore::<T>(erased, key)
    }

    async fn get_or_init_singleton(&self, entry: &ServiceEntry) -> DiResult<ErasedInstance> {
        let key = entry.key.clone();
        let factory = entry.factory.clone();
        let shut_down = self.shut_down.clone();
        entry
            .singleton
            .get_or_try_init(|| async move {
                if shut_down.load(Ordering::Acquire) {
                    return Err(DiError::ShutDown);
                }
                factory().map_err(|e| DiError::Factory {
                    service: key,
                    message: e.to_string(),
                })
            })
            .await
            .map(Arc::clone)
    }

    async fn get_or_init_scoped(
        &self,
        entry: &ServiceEntry,
        scope: &Scope,
    ) -> DiResult<ErasedInstance> {
        let cell = scope.inner.cell_for(&entry.key)?;
        let key = entry.key.clone();
        let factory = entry.factory.clone();
        let scope_state = scope.inner.clone();
        cell.get_or_try_init(|| async move {
            if scope_state.is_closed() {
                return Err(DiError::ScopeClosed);
            }
            factory().map_err(|e| DiError::Factory {
                service: key,
                message: e.to_string(),
            })
        })
        .await
        .map(Arc::clone)
    }
}
