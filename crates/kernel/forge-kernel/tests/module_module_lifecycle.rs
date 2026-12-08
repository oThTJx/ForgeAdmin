//! Module DAG, contributions (harness-style), startup rollback.

use forge_kernel::core::ModuleId;
use forge_kernel::lifecycle::ApplicationState;
use forge_kernel::module::{
    Module, ModuleAppBuilder, ModuleDescriptor, ModuleInitContext, ModuleResult,
    ModuleShutdownContext,
};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

struct SeqModule {
    id: &'static str,
    deps: Vec<&'static str>,
    fail_init: bool,
    log: Arc<std::sync::Mutex<Vec<&'static str>>>,
    shut_log: Arc<std::sync::Mutex<Vec<&'static str>>>,
}

impl Module for SeqModule {
    fn descriptor(&self) -> ModuleDescriptor {
        let mut d = ModuleDescriptor::new(self.id);
        for dep in &self.deps {
            d = d.depends_on(*dep);
        }
        d
    }

    fn initialize<'a>(
        &'a self,
        _ctx: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async move {
            if self.fail_init {
                return Err(forge_kernel::module::ModuleError::Message(format!(
                    "{} failed",
                    self.id
                )));
            }
            self.log.lock().unwrap().push(self.id);
            Ok(())
        })
    }

    fn shutdown<'a>(
        &'a self,
        _ctx: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async move {
            self.shut_log.lock().unwrap().push(self.id);
            Ok(())
        })
    }
}

#[tokio::test]
async fn topological_init_and_reverse_shutdown() {
    let log = Arc::new(std::sync::Mutex::new(Vec::new()));
    let shut = Arc::new(std::sync::Mutex::new(Vec::new()));

    let mut app = ModuleAppBuilder::new()
        .module(SeqModule {
            id: "app.orders",
            deps: vec!["app.users", "forge.data"],
            fail_init: false,
            log: log.clone(),
            shut_log: shut.clone(),
        })
        .module(SeqModule {
            id: "app.users",
            deps: vec!["forge.data"],
            fail_init: false,
            log: log.clone(),
            shut_log: shut.clone(),
        })
        .module(SeqModule {
            id: "forge.data",
            deps: vec![],
            fail_init: false,
            log: log.clone(),
            shut_log: shut.clone(),
        })
        .build()
        .unwrap();

    app.start().await.unwrap();
    assert_eq!(app.state(), ApplicationState::Running);
    assert_eq!(
        &*log.lock().unwrap(),
        &["forge.data", "app.users", "app.orders"]
    );

    app.shutdown().await.unwrap();
    assert_eq!(app.state(), ApplicationState::Stopped);
    assert_eq!(
        &*shut.lock().unwrap(),
        &["app.orders", "app.users", "forge.data"]
    );
}

#[tokio::test]
async fn init_failure_rolls_back_prior_modules() {
    let log = Arc::new(std::sync::Mutex::new(Vec::new()));
    let shut = Arc::new(std::sync::Mutex::new(Vec::new()));

    let mut app = ModuleAppBuilder::new()
        .module(SeqModule {
            id: "a",
            deps: vec![],
            fail_init: false,
            log: log.clone(),
            shut_log: shut.clone(),
        })
        .module(SeqModule {
            id: "b",
            deps: vec!["a"],
            fail_init: false,
            log: log.clone(),
            shut_log: shut.clone(),
        })
        .module(SeqModule {
            id: "c",
            deps: vec!["b"],
            fail_init: true,
            log: log.clone(),
            shut_log: shut.clone(),
        })
        .build()
        .unwrap();

    let err = app.start().await.unwrap_err();
    assert!(matches!(
        err,
        forge_kernel::module::ModuleError::Initialize { module, .. } if module == ModuleId::new("c")
    ));
    assert_eq!(app.state(), ApplicationState::Failed);
    // a,b initialized then shut down in reverse
    assert_eq!(&*shut.lock().unwrap(), &["b", "a"]);
}

#[tokio::test]
async fn cycle_detected_at_build() {
    let log = Arc::new(std::sync::Mutex::new(Vec::new()));
    let shut = Arc::new(std::sync::Mutex::new(Vec::new()));
    let err = match ModuleAppBuilder::new()
        .module(SeqModule {
            id: "a",
            deps: vec!["b"],
            fail_init: false,
            log: log.clone(),
            shut_log: shut.clone(),
        })
        .module(SeqModule {
            id: "b",
            deps: vec!["a"],
            fail_init: false,
            log,
            shut_log: shut,
        })
        .build()
    {
        Err(e) => e,
        Ok(_) => panic!("expected cycle"),
    };
    assert!(matches!(
        err,
        forge_kernel::module::ModuleError::DependencyCycle { .. }
    ));
}

#[tokio::test]
async fn optional_dependency_absent_still_builds() {
    let log = Arc::new(std::sync::Mutex::new(Vec::new()));
    let shut = Arc::new(std::sync::Mutex::new(Vec::new()));

    struct OptModule {
        log: Arc<std::sync::Mutex<Vec<&'static str>>>,
        shut: Arc<std::sync::Mutex<Vec<&'static str>>>,
    }
    impl Module for OptModule {
        fn descriptor(&self) -> ModuleDescriptor {
            ModuleDescriptor::new("app.core").optionally_depends_on("forge.agent")
        }
        fn initialize<'a>(
            &'a self,
            _: &'a ModuleInitContext,
        ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
            Box::pin(async move {
                self.log.lock().unwrap().push("app.core");
                Ok(())
            })
        }
        fn shutdown<'a>(
            &'a self,
            _: &'a ModuleShutdownContext,
        ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
            Box::pin(async move {
                self.shut.lock().unwrap().push("app.core");
                Ok(())
            })
        }
    }

    let mut app = ModuleAppBuilder::new()
        .module(OptModule {
            log: log.clone(),
            shut,
        })
        .build()
        .unwrap();
    app.start().await.unwrap();
    assert_eq!(&*log.lock().unwrap(), &["app.core"]);
}

#[test]
fn capability_contract_rejects_invalid_module_version() {
    let err = ModuleDescriptor::new("app.bad")
        .try_version("not-a-version")
        .expect_err("invalid semver");
    assert!(matches!(
        err,
        forge_kernel::module::ModuleError::InvalidVersion { .. }
    ));
}

#[test]
fn capability_contract_default_module_version_is_semver() {
    let d = ModuleDescriptor::new("app.ok");
    assert_eq!(d.version.to_string(), "0.1.0");
    d.validate().expect("default descriptor valid");
    // Capability ids are intentionally absent from ModuleDescriptor.
    let _ = d.provides;
    let _ = d.requires;
}

#[tokio::test]
async fn di_service_bound_by_host() {
    use std::sync::Arc as StdArc;

    struct Counter(AtomicUsize);
    struct CounterModule;
    impl Module for CounterModule {
        fn descriptor(&self) -> ModuleDescriptor {
            ModuleDescriptor::new("app.counter")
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

    let mut builder = ModuleAppBuilder::new();
    builder
        .services_mut()
        .singleton(|| Ok(Counter(AtomicUsize::new(0))))
        .unwrap();
    let app = builder.module(CounterModule).build().unwrap();
    let c: StdArc<Counter> = app.container().resolve().unwrap();
    c.0.fetch_add(1, Ordering::SeqCst);
    assert_eq!(c.0.load(Ordering::SeqCst), 1);
}
