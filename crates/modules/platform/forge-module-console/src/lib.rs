//! Platform console module: product / tenant / menu management surfaces.
//! Compiled only in the `platform` SKU (feature `module-console`);
//! depends on `forge-module-system` ports one way (console -> system).

use forge_assembly::{ContributedModule, ModuleContributions};
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleResult, ModuleShutdownContext,
};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub const MODULE_ID: &str = "forge.module.console";

pub struct ConsoleModule;

pub fn build() -> ModuleResult<Arc<dyn ContributedModule>> {
    Ok(Arc::new(ConsoleModule))
}

pub fn catalog_descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(MODULE_ID)
        .module_kind(forge_kernel::module::ModuleKind::Platform)
        .try_version(env!("CARGO_PKG_VERSION"))
        .expect("CARGO_PKG_VERSION must be valid semver")
}

impl Module for ConsoleModule {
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

impl ContributedModule for ConsoleModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        Ok(ModuleContributions::default())
    }
}
