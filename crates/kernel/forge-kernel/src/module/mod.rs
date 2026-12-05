//! Module assembly: DAG, registrar, contributions (ADR-001/003/004).
//!
//! Does not depend on forge-web / forge-admin-runtime / forge-agent.

mod contribution;
mod descriptor;
mod error;
mod factory;
mod graph;
mod hook;
mod registrar;
mod registry;
mod runner;

pub use contribution::ContributionRegistry;
pub use descriptor::{
    DependencyKind, ModuleDependency, ModuleDependencyKind, ModuleDescriptor, SeamName,
};
pub use graph::topological_order;
pub use hook::HookSet;
pub use semver::Version as ModuleVersion;
pub use error::{ModuleError, ModuleResult};
pub use factory::{
    compiled, compiled_ids, ModuleBuildContext, ModuleRegistrationEntry, ServiceBag,
};
pub use registrar::ModuleRegistrar;
pub use registry::ModuleRegistry;
pub use runner::{ModuleApp, ModuleAppBuilder, ModuleRegistration, StartupReport};

use crate::core::ModuleId;
use crate::lifecycle::ResourceJournal;
use std::future::Future;
use std::pin::Pin;

/// Object-safe module boundary for runtime init/shutdown.
pub trait Module: Send + Sync + 'static {
    fn descriptor(&self) -> ModuleDescriptor;

    fn register(&self, registrar: &mut ModuleRegistrar) -> ModuleResult<()>;

    fn initialize<'a>(
        &'a self,
        ctx: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>>;

    fn shutdown<'a>(
        &'a self,
        ctx: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>>;
}

pub struct ModuleInitContext {
    pub module_id: ModuleId,
    pub journal: std::sync::Mutex<ResourceJournal>,
}

impl ModuleInitContext {
    pub fn new(module_id: ModuleId) -> Self {
        Self {
            module_id,
            journal: std::sync::Mutex::new(ResourceJournal::new()),
        }
    }
}

pub struct ModuleShutdownContext {
    pub module_id: ModuleId,
}
