//! Worker Profile Module with a typed job contribution.

use forge_assembly::{ContributedModule, ModuleContributions};
use forge_jobs::{JobDefinition, JobFuture, JobHandler, JobHandlerContribution, JobInvokeContext};
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleResult, ModuleShutdownContext,
};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub const MODULE_ID: &str = "forge.module.worker";
pub const ECHO_JOB_NAME: &str = "demo.echo.worker";

#[derive(Debug, Default, Clone, Copy)]
pub struct WorkerModule;

struct EchoJob;

impl JobHandler for EchoJob {
    fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move { Ok(ctx.payload.clone()) })
    }
}

/// Catalog / preflight descriptor (same body as [`Module::descriptor`]).
pub fn catalog_descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(MODULE_ID)
        .module_kind(forge_kernel::module::ModuleKind::Internal)
        .try_version(env!("CARGO_PKG_VERSION"))
        .expect("CARGO_PKG_VERSION must be valid semver")
        .provides("jobs.worker")
}

pub fn build() -> ModuleResult<std::sync::Arc<dyn ContributedModule>> {
    Ok(std::sync::Arc::new(WorkerModule))
}

pub fn describe(module_id: &str) -> Option<ModuleDescriptor> {
    (module_id == MODULE_ID).then(catalog_descriptor)
}

impl Module for WorkerModule {
    fn descriptor(&self) -> ModuleDescriptor {
        catalog_descriptor()
    }

    fn initialize<'a>(
        &'a self,
        _ctx: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn shutdown<'a>(
        &'a self,
        _ctx: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

impl ContributedModule for WorkerModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        Ok(ModuleContributions {
            jobs: JobHandlerContribution::single(
                JobDefinition::new(ECHO_JOB_NAME).permission("task.run"),
                Arc::new(EchoJob),
            ),
            ..ModuleContributions::default()
        })
    }
}
