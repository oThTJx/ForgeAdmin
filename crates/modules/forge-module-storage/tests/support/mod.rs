use forge_kernel::module::{
    Module, ModuleAppBuilder, ModuleDescriptor, ModuleInitContext, ModuleRegistrar, ModuleResult,
    ModuleShutdownContext,
};
use forge_module_storage::StorageModule;
use forge_web::{Router, RouterContribution};
use std::future::Future;
use std::pin::Pin;

struct TestSystemModule;

impl Module for TestSystemModule {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new("forge.module.test-system").provides("admin.system")
    }

    fn register(&self, _registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        Ok(())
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

pub fn storage_router() -> Router {
    let mut app = ModuleAppBuilder::new()
        .module(TestSystemModule)
        .module(StorageModule)
        .build()
        .expect("assemble storage module");
    app.contributions_mut()
        .take::<RouterContribution>()
        .expect("storage route contribution")
        .router
}
