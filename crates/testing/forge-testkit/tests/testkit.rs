use forge_kernel::lifecycle::ApplicationState;
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleRegistrar, ModuleResult,
    ModuleShutdownContext,
};
use forge_testkit::{TestAppBuilder, TestClock, TestTrace};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

struct ProbeModule {
    id: &'static str,
    log: Arc<Mutex<Vec<&'static str>>>,
}

impl Module for ProbeModule {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new(self.id)
    }

    fn register(&self, _registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        Ok(())
    }

    fn initialize<'a>(
        &'a self,
        _ctx: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async move {
            self.log.lock().unwrap().push(self.id);
            Ok(())
        })
    }

    fn shutdown<'a>(
        &'a self,
        _ctx: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

#[tokio::test]
async fn minimal_app_starts_and_retains_trace() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let clock = TestClock::fixed(UNIX_EPOCH + Duration::from_secs(100));
    let trace = TestTrace::new();

    let mut app = TestAppBuilder::new()
        .clock(clock.clone())
        .trace(trace.clone())
        .module(ProbeModule {
            id: "app.probe",
            log: log.clone(),
        })
        .build()
        .expect("build");

    assert_eq!(app.state(), ApplicationState::Built);
    assert!(trace.contains("app.built"));

    let report = app.start().await.expect("start");
    assert_eq!(app.state(), ApplicationState::Running);
    assert_eq!(report.initialized.len(), 1);
    assert_eq!(&*log.lock().unwrap(), &["app.probe"]);

    let names = app.trace().names();
    assert!(names.iter().any(|n| n == "app.starting"));
    assert!(names.iter().any(|n| n == "module.initialized:app.probe"));
    assert!(names.iter().any(|n| n == "app.started"));

    clock.advance(Duration::from_secs(5));
    assert_eq!(
        app.clock().now(),
        UNIX_EPOCH + Duration::from_secs(105)
    );

    app.shutdown().await.expect("shutdown");
    assert_eq!(app.state(), ApplicationState::Stopped);
    assert!(app.trace().contains("app.stopped"));
}

#[tokio::test]
async fn clock_advance_is_shared_across_clones() {
    let clock = TestClock::epoch();
    let twin = clock.clone();
    clock.advance(Duration::from_millis(250));
    assert_eq!(twin.now(), UNIX_EPOCH + Duration::from_millis(250));
}
