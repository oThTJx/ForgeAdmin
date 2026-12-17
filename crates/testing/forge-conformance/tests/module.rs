//! Module conformance kit (Plan 3B Task 1).

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use forge_assembly::{ContributedModule, ModuleContributions};
use forge_compose::{HostKind, ModuleRow, ResolvedProfile};
use forge_conformance::{
    check_module_conformance, ModuleConformanceInput, CODE_CONTRIBUTION, CODE_CYCLE, CODE_SEAM,
    CODE_SHUTDOWN,
};
use forge_jobs::{JobDefinition, JobFuture, JobHandler, JobHandlerContribution, JobInvokeContext};
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleResult, ModuleShutdownContext,
};
use serde_json::json;

#[derive(Default)]
struct OkModule;

impl Module for OkModule {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new("forge.module.ok").provides("demo.ok")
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

impl ContributedModule for OkModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        Ok(ModuleContributions::default())
    }
}

struct CycleA;
struct CycleB;

impl Module for CycleA {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new("forge.module.cycle.a")
            .provides("seam.a")
            .requires("seam.b")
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

impl ContributedModule for CycleA {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        Ok(ModuleContributions::default())
    }
}

impl Module for CycleB {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new("forge.module.cycle.b")
            .provides("seam.b")
            .requires("seam.a")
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

impl ContributedModule for CycleB {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        Ok(ModuleContributions::default())
    }
}

struct MissingSeamModule;

impl Module for MissingSeamModule {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new("forge.module.missing").requires("nowhere.seam")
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

impl ContributedModule for MissingSeamModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        Ok(ModuleContributions::default())
    }
}

struct Echo;
impl JobHandler for Echo {
    fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move { Ok(ctx.payload.clone()) })
    }
}

/// Contributes jobs without declaring a jobs.* seam.
struct UndeclaredJobsModule;

impl Module for UndeclaredJobsModule {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new("forge.module.undeclared")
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

impl ContributedModule for UndeclaredJobsModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        Ok(ModuleContributions {
            jobs: JobHandlerContribution::single(
                JobDefinition::new("ghost.echo").permission("task.run"),
                Arc::new(Echo),
            ),
            ..ModuleContributions::default()
        })
    }
}

struct LeakModule;

impl Module for LeakModule {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new("forge.module.leak").provides("demo.leak")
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
            tokio::time::sleep(Duration::from_secs(5)).await;
            Ok(())
        })
    }
}

impl ContributedModule for LeakModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        Ok(ModuleContributions::default())
    }
}

fn row(module: &str) -> ModuleRow {
    ModuleRow {
        id: module.into(),
        module: module.into(),
        enable: true,
        config: toml::Value::Table(Default::default()),
    }
}

#[test]
fn valid_non_crud_module_passes() {
    let profile = ResolvedProfile {
        name: "demo".into(),
        kind: HostKind::Minimal,
        modules: vec![row("forge.module.ok")],
        ai: None,
        assistant: None,
        compile_features: vec![],
        compile_declared: false,
    };
    check_module_conformance(ModuleConformanceInput {
        modules: vec![Arc::new(OkModule)],
        profiles: vec![profile],
        expected_capabilities: vec![],
    })
    .expect("ok module");
}

#[test]
fn seam_cycle_fails_closed() {
    let err = check_module_conformance(ModuleConformanceInput {
        modules: vec![Arc::new(CycleA), Arc::new(CycleB)],
        profiles: vec![],
        expected_capabilities: vec![],
    })
    .expect_err("cycle");
    assert_eq!(err.code, CODE_CYCLE);
}

#[test]
fn missing_seam_fails_closed() {
    let err = check_module_conformance(ModuleConformanceInput {
        modules: vec![Arc::new(MissingSeamModule)],
        profiles: vec![],
        expected_capabilities: vec![],
    })
    .expect_err("missing");
    assert_eq!(err.code, CODE_SEAM);
}

#[test]
fn undeclared_job_contribution_fails() {
    let err = check_module_conformance(ModuleConformanceInput {
        modules: vec![Arc::new(UndeclaredJobsModule)],
        profiles: vec![],
        expected_capabilities: vec![],
    })
    .expect_err("undeclared");
    assert_eq!(err.code, CODE_CONTRIBUTION);
}

#[test]
fn shutdown_leak_fails_closed() {
    let err = check_module_conformance(ModuleConformanceInput {
        modules: vec![Arc::new(LeakModule)],
        profiles: vec![],
        expected_capabilities: vec![],
    })
    .expect_err("leak");
    assert_eq!(err.code, CODE_SHUTDOWN);
    let _ = json!({"ok": true});
}
