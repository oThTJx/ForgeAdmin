//! Test application harness around Kernel [`ModuleApp`].

use crate::time::TestClock;
use crate::trace::TestTrace;
use forge_kernel::lifecycle::ApplicationState;
use forge_kernel::module::{
    Module, ModuleApp, ModuleAppBuilder, ModuleError, ModuleResult, StartupReport,
};
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

/// Fluent builder for an in-memory test host.
pub struct TestAppBuilder {
    inner: ModuleAppBuilder,
    clock: TestClock,
    trace: TestTrace,
}

impl TestAppBuilder {
    pub fn new() -> Self {
        Self {
            inner: ModuleAppBuilder::new(),
            clock: TestClock::fixed(UNIX_EPOCH + Duration::from_secs(1_700_000_000)),
            trace: TestTrace::new(),
        }
    }

    pub fn module(mut self, module: impl Module) -> Self {
        self.inner = self.inner.module(module);
        self
    }

    pub fn module_arc(mut self, module: Arc<dyn Module>) -> Self {
        self.inner = self.inner.module_arc(module);
        self
    }

    pub fn clock(mut self, clock: TestClock) -> Self {
        self.clock = clock;
        self
    }

    pub fn trace(mut self, trace: TestTrace) -> Self {
        self.trace = trace;
        self
    }

    pub fn build(self) -> ModuleResult<TestApp> {
        let app = self.inner.build()?;
        self.trace
            .record_now(&self.clock, "app.built");
        Ok(TestApp {
            app,
            clock: self.clock,
            trace: self.trace,
        })
    }
}

impl Default for TestAppBuilder {
    fn default() -> Self {
        Self::new()
    }
}

/// Running (or built) test host with clock + trace handles.
pub struct TestApp {
    app: ModuleApp,
    clock: TestClock,
    trace: TestTrace,
}

impl TestApp {
    pub fn state(&self) -> ApplicationState {
        self.app.state()
    }

    pub fn clock(&self) -> &TestClock {
        &self.clock
    }

    pub fn trace(&self) -> &TestTrace {
        &self.trace
    }

    pub fn app(&self) -> &ModuleApp {
        &self.app
    }

    pub fn app_mut(&mut self) -> &mut ModuleApp {
        &mut self.app
    }

    pub async fn start(&mut self) -> ModuleResult<StartupReport> {
        self.trace.record_now(&self.clock, "app.starting");
        match self.app.start().await {
            Ok(report) => {
                for id in &report.initialized {
                    self.trace.record_with(
                        format!("module.initialized:{id}"),
                        self.clock.now(),
                        Some(json!({ "module": id.to_string() })),
                    );
                }
                self.trace.record_now(&self.clock, "app.started");
                Ok(report)
            }
            Err(err) => {
                self.trace.record_with(
                    "app.start_failed",
                    self.clock.now(),
                    Some(json!({ "error": err.to_string() })),
                );
                Err(err)
            }
        }
    }

    pub async fn shutdown(&mut self) -> ModuleResult<()> {
        self.trace.record_now(&self.clock, "app.stopping");
        self.app.shutdown().await.map_err(|e| {
            self.trace.record_with(
                "app.shutdown_failed",
                self.clock.now(),
                Some(json!({ "error": e.to_string() })),
            );
            e
        })?;
        self.trace.record_now(&self.clock, "app.stopped");
        Ok(())
    }
}

/// Map kernel module errors into a stable alias for callers.
pub type TestAppError = ModuleError;
