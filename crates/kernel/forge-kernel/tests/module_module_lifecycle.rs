//! Module DAG, contributions (harness-style), startup rollback.

use forge_kernel::core::ModuleId;
use forge_kernel::lifecycle::ApplicationState;
use forge_kernel::module::{
    Module, ModuleAppBuilder, ModuleDescriptor, ModuleInitContext, ModuleRegistrar, ModuleResult,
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

    fn register(&self, _registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        Ok(())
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

/// Capability-style contribution: Core never names this type in its crate  
/// only the test (standing in for forge-web) does.
#[derive(Debug, Clone, PartialEq, Eq)]
struct WebContribution {
    routes: Vec<&'static str>,
}

struct WebModule;

impl Module for WebModule {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new("forge.web")
    }

    fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        registrar.contribute(WebContribution {
            routes: vec!["/health"],
        })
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

struct ApiOnlyModule;

impl Module for ApiOnlyModule {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new("app.api").depends_on("forge.web")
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

#[tokio::test]
async fn typed_contribution_without_core_knowing_web() {
    let mut app = ModuleAppBuilder::new()
        .module(WebModule)
        .module(ApiOnlyModule)
        .build()
        .unwrap();
    let web = app
        .contributions()
        .get::<WebContribution>()
        .cloned()
        .expect("web contribution present");
    assert_eq!(web.routes, vec!["/health"]);

    // Freeze: cannot contribute after build
    // (contributions frozen inside build)
    app.start().await.unwrap();
    app.shutdown().await.unwrap();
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
        fn register(&self, _: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
            Ok(())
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

/// Stand-ins for Router / Job / AdminResource contributions: Kernel remains
/// generic and Modules may register them without Capability metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RouterContribution {
    paths: Vec<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct JobHandlerContribution {
    name: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AdminResourceContribution {
    resource: &'static str,
}

struct CompatProjectionModule;

impl Module for CompatProjectionModule {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new("forge.compat")
            .try_version("1.2.3")
            .expect("valid")
    }

    fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        registrar.contribute(RouterContribution {
            paths: vec!["/compat"],
        })?;
        registrar.contribute(JobHandlerContribution { name: "compat.job" })?;
        registrar.contribute(AdminResourceContribution {
            resource: "compat",
        })?;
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

#[tokio::test]
async fn capability_contract_legacy_contributions_register_without_capability_metadata() {
    let mut app = ModuleAppBuilder::new()
        .module(CompatProjectionModule)
        .build()
        .unwrap();
    assert_eq!(
        app.contributions()
            .get::<RouterContribution>()
            .expect("router")
            .paths,
        vec!["/compat"]
    );
    assert_eq!(
        app.contributions()
            .get::<JobHandlerContribution>()
            .expect("job")
            .name,
        "compat.job"
    );
    assert_eq!(
        app.contributions()
            .get::<AdminResourceContribution>()
            .expect("admin resource")
            .resource,
        "compat"
    );
    app.start().await.unwrap();
    app.shutdown().await.unwrap();
}

#[tokio::test]
async fn di_service_registered_by_module() {
    use forge_kernel::di::DiResult;
    use std::sync::Arc as StdArc;

    struct Counter(AtomicUsize);
    struct CounterModule;
    impl Module for CounterModule {
        fn descriptor(&self) -> ModuleDescriptor {
            ModuleDescriptor::new("app.counter")
        }
        fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
            registrar
                .services()
                .singleton::<Counter>(|| Ok(Counter(AtomicUsize::new(0))))?;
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

    let app = ModuleAppBuilder::new()
        .module(CounterModule)
        .build()
        .unwrap();
    let c: StdArc<Counter> = app.container().resolve().await.unwrap();
    c.0.fetch_add(1, Ordering::SeqCst);
    assert_eq!(c.0.load(Ordering::SeqCst), 1);
    let _ = DiResult::Ok(());
}
