use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use forge_kernel::module::{
    HookSet, Module, ModuleAppBuilder, ModuleDescriptor, ModuleInitContext, ModuleRegistrar,
    ModuleResult, ModuleShutdownContext,
};

trait Rule: Send + Sync {
    fn name(&self) -> &'static str;
}

struct NamedRule(&'static str);

impl Rule for NamedRule {
    fn name(&self) -> &'static str {
        self.0
    }
}

struct ModuleA;
struct ModuleB;
struct ModuleC;

impl Module for ModuleA {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new("forge.module.a")
    }

    fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        registrar.add_hook::<Arc<dyn Rule>>(Arc::new(NamedRule("a1")))?;
        registrar.add_hook::<Arc<dyn Rule>>(Arc::new(NamedRule("a2")))?;
        Ok(())
    }

    fn initialize<'a>(
        &'a self,
        _: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn shutdown<'a>(
        &'a self,
        _: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

impl Module for ModuleB {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new("forge.module.b")
    }

    fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        registrar.add_hook::<Arc<dyn Rule>>(Arc::new(NamedRule("b1")))?;
        Ok(())
    }

    fn initialize<'a>(
        &'a self,
        _: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn shutdown<'a>(
        &'a self,
        _: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

impl Module for ModuleC {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new("forge.module.c")
    }

    fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        registrar.add_hook::<Arc<dyn Rule>>(Arc::new(NamedRule("c1")))?;
        Ok(())
    }

    fn initialize<'a>(
        &'a self,
        _: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn shutdown<'a>(
        &'a self,
        _: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

#[tokio::test]
async fn three_modules_merge_hooks_in_registration_order() {
    let app = ModuleAppBuilder::new()
        .module(ModuleA)
        .module(ModuleB)
        .module(ModuleC)
        .build()
        .expect("build");
    let set = app
        .contributions()
        .get::<HookSet<Arc<dyn Rule>>>()
        .expect("hook set");
    let names: Vec<&str> = set.iter().map(|r| r.name()).collect();
    assert_eq!(names, vec!["a1", "a2", "b1", "c1"]);
    assert_eq!(set.len(), 4, "one module may register twice");
}
