use forge_kernel::module::{
    Module, ModuleBuildContext, ModuleDescriptor, ModuleInitContext, ModuleResult,
    ModuleShutdownContext, ServiceBag,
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

fn build(ctx: &ModuleBuildContext) -> ModuleResult<Arc<dyn Module>> {
    let service = ctx.require::<TestService>()?;
    Ok(Arc::new(TestModule { service }) as Arc<dyn Module>)
}

#[test]
fn explicit_build_exposes_descriptor_and_requires_service() {
    assert_eq!(test_descriptor().id.as_str(), TEST_ID);

    let empty = ModuleBuildContext::new(Arc::new(ServiceBag::new()));
    let msg = match build(&empty) {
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
    let module = build(&ctx).expect("build with service");
    assert_eq!(module.descriptor().id.as_str(), TEST_ID);
}
