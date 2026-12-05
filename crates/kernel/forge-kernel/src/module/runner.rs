use super::contribution::ContributionRegistry;
use super::error::{ModuleError, ModuleResult};
use super::registry::ModuleRegistry;
use super::{Module, ModuleInitContext, ModuleShutdownContext};
use crate::core::ModuleId;
use crate::di::{Container, ContainerBuilder};
use crate::lifecycle::{ApplicationState, ResourceJournal, ShutdownCoordinator, ShutdownReport};
use std::sync::Arc;

#[derive(Debug, Default, Clone)]
pub struct StartupReport {
    pub initialized: Vec<ModuleId>,
}

pub struct ModuleAppBuilder {
    modules: Vec<Arc<dyn Module>>,
    services: ContainerBuilder,
}

impl ModuleAppBuilder {
    pub fn new() -> Self {
        Self {
            modules: Vec::new(),
            services: ContainerBuilder::new(),
        }
    }

    /// Seed host foundations (e.g. `Executor`) before module `register`.
    pub fn with_services(mut self, services: ContainerBuilder) -> Self {
        self.services = services;
        self
    }

    pub fn services_mut(&mut self) -> &mut ContainerBuilder {
        &mut self.services
    }

    pub fn module(mut self, module: impl Module) -> Self {
        self.modules.push(Arc::new(module));
        self
    }

    pub fn module_arc(mut self, module: Arc<dyn Module>) -> Self {
        self.modules.push(module);
        self
    }

    /// Describe → validate Module versions (semver) → resolve DAG → register contributions
    /// into the open ContainerBuilder.
    ///
    /// Capability ids are not part of [`ModuleDescriptor`]; ownership comes from the
    /// Module that contributes a CapabilityContribution (contracts crate). Kernel stays
    /// free of `forge-contracts`.
    ///
    /// Host may bind additional seams on [`ModuleRegistration::services_mut`] before
    /// [`ModuleRegistration::finish`].
    pub fn register(self) -> ModuleResult<ModuleRegistration> {
        let registry = ModuleRegistry::from_modules(self.modules)?;
        let mut services = self.services;
        let mut contributions = ContributionRegistry::new();
        registry.register_all(&mut services, &mut contributions)?;
        contributions.freeze();

        Ok(ModuleRegistration {
            registry,
            contributions,
            services,
            state: ApplicationState::Built,
            initialized: Vec::new(),
            journals: Vec::new(),
            shutdown: Arc::new(ShutdownCoordinator::new()),
        })
    }

    /// Register modules and immediately seal the DI container (tests / simple hosts).
    pub fn build(self) -> ModuleResult<ModuleApp> {
        self.register()?.finish()
    }
}

impl Default for ModuleAppBuilder {
    fn default() -> Self {
        Self::new()
    }
}

/// Post-register, pre-seal assembly: contributions frozen, ContainerBuilder still open.
pub struct ModuleRegistration {
    registry: ModuleRegistry,
    contributions: ContributionRegistry,
    services: ContainerBuilder,
    state: ApplicationState,
    initialized: Vec<ModuleId>,
    journals: Vec<(ModuleId, ResourceJournal)>,
    shutdown: Arc<ShutdownCoordinator>,
}

impl ModuleRegistration {
    pub fn contributions(&self) -> &ContributionRegistry {
        &self.contributions
    }

    pub fn contributions_mut(&mut self) -> &mut ContributionRegistry {
        &mut self.contributions
    }

    pub fn services_mut(&mut self) -> &mut ContainerBuilder {
        &mut self.services
    }

    pub fn shutdown_coordinator(&self) -> Arc<ShutdownCoordinator> {
        self.shutdown.clone()
    }

    /// Run module `initialize` hooks (does not require a sealed Container).
    pub async fn start(&mut self) -> ModuleResult<StartupReport> {
        self.state = self.state.transition(ApplicationState::Starting)?;
        let order: Vec<ModuleId> = self.registry.order().to_vec();

        for id in order {
            let module = self.registry.get(&id).expect("module present").clone();
            let ctx = ModuleInitContext::new(id.clone());
            if let Err(e) = module.initialize(&ctx).await {
                let mut journal = ctx.journal.into_inner().unwrap_or_else(|p| p.into_inner());
                let _ = journal.release_all().await;
                self.rollback().await;
                self.state = ApplicationState::Failed;
                return Err(ModuleError::Initialize {
                    module: id,
                    message: e.to_string(),
                });
            }
            let journal = ctx.journal.into_inner().unwrap_or_else(|p| p.into_inner());
            self.journals.push((id.clone(), journal));
            self.initialized.push(id);
        }

        self.state = ApplicationState::Running;
        Ok(StartupReport {
            initialized: self.initialized.clone(),
        })
    }

    async fn rollback(&mut self) {
        while let Some((id, mut journal)) = self.journals.pop() {
            let _ = journal.release_all().await;
            if let Some(module) = self.registry.get(&id) {
                let ctx = ModuleShutdownContext {
                    module_id: id.clone(),
                };
                let _ = module.shutdown(&ctx).await;
            }
            self.initialized.retain(|x| x != &id);
        }
        self.initialized.clear();
    }

    /// Seal DI and produce a running [`ModuleApp`].
    pub fn finish(self) -> ModuleResult<ModuleApp> {
        let container = self.services.build()?;
        Ok(ModuleApp {
            registry: self.registry,
            container,
            contributions: self.contributions,
            state: self.state,
            initialized: self.initialized,
            journals: self.journals,
            shutdown: self.shutdown,
        })
    }
}

pub struct ModuleApp {
    registry: ModuleRegistry,
    container: Container,
    contributions: ContributionRegistry,
    state: ApplicationState,
    initialized: Vec<ModuleId>,
    journals: Vec<(ModuleId, ResourceJournal)>,
    shutdown: Arc<ShutdownCoordinator>,
}

impl ModuleApp {
    pub fn state(&self) -> ApplicationState {
        self.state
    }

    pub fn container(&self) -> &Container {
        &self.container
    }

    pub fn contributions(&self) -> &ContributionRegistry {
        &self.contributions
    }

    /// Host may take typed contribution bags after build when modules register them.
    pub fn contributions_mut(&mut self) -> &mut ContributionRegistry {
        &mut self.contributions
    }

    pub fn shutdown_coordinator(&self) -> Arc<ShutdownCoordinator> {
        self.shutdown.clone()
    }

    pub async fn start(&mut self) -> ModuleResult<StartupReport> {
        self.state = self.state.transition(ApplicationState::Starting)?;
        let order: Vec<ModuleId> = self.registry.order().to_vec();

        for id in order {
            let module = self.registry.get(&id).expect("module present").clone();
            let ctx = ModuleInitContext::new(id.clone());
            if let Err(e) = module.initialize(&ctx).await {
                let mut journal = ctx.journal.into_inner().unwrap_or_else(|p| p.into_inner());
                let _ = journal.release_all().await;
                self.rollback().await;
                self.state = ApplicationState::Failed;
                return Err(ModuleError::Initialize {
                    module: id,
                    message: e.to_string(),
                });
            }
            let journal = ctx.journal.into_inner().unwrap_or_else(|p| p.into_inner());
            self.journals.push((id.clone(), journal));
            self.initialized.push(id);
        }

        self.state = ApplicationState::Running;
        Ok(StartupReport {
            initialized: self.initialized.clone(),
        })
    }

    async fn rollback(&mut self) {
        while let Some((id, mut journal)) = self.journals.pop() {
            let _ = journal.release_all().await;
            if let Some(module) = self.registry.get(&id) {
                let ctx = ModuleShutdownContext {
                    module_id: id.clone(),
                };
                let _ = module.shutdown(&ctx).await;
            }
            self.initialized.retain(|x| x != &id);
        }
        self.initialized.clear();
    }

    pub async fn shutdown(&mut self) -> ModuleResult<ShutdownReport> {
        self.shutdown_inner(None).await
    }

    /// KERNEL-MVP #9: if graceful work exceeds `deadline`, still finish best-effort
    /// cleanup and return a report that records the timeout.
    pub async fn shutdown_with_timeout(
        &mut self,
        deadline: std::time::Duration,
    ) -> ModuleResult<ShutdownReport> {
        self.shutdown_inner(Some(deadline)).await
    }

    async fn shutdown_inner(
        &mut self,
        deadline: Option<std::time::Duration>,
    ) -> ModuleResult<ShutdownReport> {
        if self.state == ApplicationState::Stopped {
            return Ok(ShutdownReport::default());
        }

        match self.state {
            ApplicationState::Running | ApplicationState::Failed | ApplicationState::Starting => {
                self.state = ApplicationState::Stopping;
            }
            ApplicationState::Built => {
                self.state = ApplicationState::Stopped;
                return Ok(ShutdownReport::default());
            }
            ApplicationState::Stopping => {}
            other => {
                return Err(ModuleError::Message(format!(
                    "cannot shutdown from state {other:?}"
                )));
            }
        }

        let cancel = self.shutdown.cancellation();
        cancel.cancel();
        // Run module hooks + journal release *before* flipping DI shut_down so
        // shutdown hooks can still resolve services.

        let work = async {
            let mut failed = Vec::new();
            let mut released = 0usize;
            while let Some(id) = self.initialized.pop() {
                if let Some(module) = self.registry.get(&id) {
                    let ctx = ModuleShutdownContext {
                        module_id: id.clone(),
                    };
                    if let Err(e) = module.shutdown(&ctx).await {
                        failed.push(format!("{id}: {e}"));
                    }
                }
                if let Some((jid, mut journal)) = self.journals.pop() {
                    debug_assert_eq!(jid, id);
                    let (ok, errs) = journal.release_all().await;
                    released += ok;
                    for e in errs {
                        failed.push(e.to_string());
                    }
                }
            }
            (released, failed)
        };

        let (released_resources, failed) = if let Some(d) = deadline {
            match tokio::time::timeout(d, work).await {
                Ok(pair) => pair,
                Err(_) => {
                    // Force path: bounded cleanup so a stuck Drop cannot hang forever.
                    let force_slice = d.min(std::time::Duration::from_secs(2));
                    let mut released = 0usize;
                    let mut forced = vec!["shutdown timed out; forced cleanup".into()];
                    while let Some((id, mut journal)) = self.journals.pop() {
                        match tokio::time::timeout(force_slice, journal.release_all()).await {
                            Ok((ok, errs)) => {
                                released += ok;
                                for e in errs {
                                    forced.push(e.to_string());
                                }
                            }
                            Err(_) => forced.push(format!(
                                "{id}: forced release timed out after {force_slice:?}"
                            )),
                        }
                        self.initialized.retain(|x| x != &id);
                    }
                    self.initialized.clear();
                    (released, forced)
                }
            }
        } else {
            work.await
        };

        self.container.shut_down();
        self.state = ApplicationState::Stopped;
        Ok(ShutdownReport {
            released_resources,
            failed_resources: failed,
        })
    }
}
