use forge_kernel::lifecycle::ApplicationState;
use forge_kernel::module::{
    Module, ModuleAppBuilder, ModuleDescriptor, ModuleInitContext, ModuleRegistrar, ModuleResult,
    ModuleShutdownContext,
};
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

struct SlowShutdown;

impl Module for SlowShutdown {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new("app.slow")
    }

    fn register(&self, _: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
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
        Box::pin(async {
            tokio::time::sleep(Duration::from_secs(60)).await;
            Ok(())
        })
    }
}

#[tokio::test]
async fn shutdown_timeout_returns_forced_report() {
    let mut app = ModuleAppBuilder::new()
        .module(SlowShutdown)
        .build()
        .unwrap();
    app.start().await.unwrap();
    let report = app
        .shutdown_with_timeout(Duration::from_millis(30))
        .await
        .unwrap();
    assert_eq!(app.state(), ApplicationState::Stopped);
    assert!(report
        .failed_resources
        .iter()
        .any(|s| s.contains("timed out")));
}
