use forge_kernel::forge_module_registration;
use forge_kernel::module::{
    compiled, compiled_ids, Module, ModuleBuildContext, ModuleDescriptor, ModuleInitContext,
    ModuleRegistrar, ModuleResult, ModuleShutdownContext, ServiceBag,
};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

const TEST_ID: &str = "forge.module.test.factory";

#[derive(Clone)]
struct TestService;

struct TestModule {
    #[allow(dead_code)]
    service: Arc<TestService>,
}

impl Module for TestModule {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new(TEST_ID)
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

fn test_descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(TEST_ID)
}

forge_module_registration!(
    TEST_ID,
    test_descriptor,
    |ctx| {
        let service = ctx.require::<TestService>()?;
        Ok(Arc::new(TestModule { service }) as Arc<dyn Module>)
    }
);

#[test]
fn compiled_entry_exposes_descriptor_and_requires_service() {
    let entry = compiled(TEST_ID).expect("test module submitted");
    assert_eq!((entry.descriptor)().id.as_str(), TEST_ID);
    assert!(compiled_ids().binary_search(&TEST_ID).is_ok());

    let empty = ModuleBuildContext::new(Arc::new(ServiceBag::new()));
    let msg = match (entry.build)(&empty) {
        Ok(_) => panic!("missing TestService should fail"),
        Err(err) => err.to_string(),
    };
    assert!(
        msg.contains("TestService"),
        "error should name the service, got: {msg}"
    );

    let mut bag = ServiceBag::new();
    bag.insert(Arc::new(TestService));
    let ctx = ModuleBuildContext::new(Arc::new(bag));
    let module = (entry.build)(&ctx).expect("build with service");
    assert_eq!(module.descriptor().id.as_str(), TEST_ID);
}

#[test]
fn unknown_id_is_none() {
    assert!(compiled("forge.module.nope").is_none());
}
