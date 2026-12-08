//! Minimal health Module used by non-Admin Profiles.

use forge_assembly::{ContributedModule, ModuleContributions};
use forge_kernel::module::{
    Module, ModuleBuildContext, ModuleDescriptor, ModuleInitContext, ModuleResult,
    ModuleShutdownContext,
};
use forge_web::{HandlerFn, Json, Router, RouterContribution, WebError};
use serde_json::json;
use std::future::Future;
use std::pin::Pin;

pub const MODULE_ID: &str = "forge.module.health";

#[derive(Debug, Default, Clone, Copy)]
pub struct HealthModule;

/// Catalog / preflight descriptor (same body as [`Module::descriptor`]).
pub fn catalog_descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(MODULE_ID)
        .try_version(env!("CARGO_PKG_VERSION"))
        .expect("CARGO_PKG_VERSION must be valid semver")
        .provides("http.health")
}

pub fn build(_ctx: &ModuleBuildContext) -> ModuleResult<std::sync::Arc<dyn ContributedModule>> {
    Ok(std::sync::Arc::new(HealthModule))
}

pub fn describe(module_id: &str) -> Option<ModuleDescriptor> {
    (module_id == MODULE_ID).then(catalog_descriptor)
}

impl Module for HealthModule {
    fn descriptor(&self) -> ModuleDescriptor {
        catalog_descriptor()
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

impl ContributedModule for HealthModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        let mut contributions = ModuleContributions::default();
        let router = Router::new().get(
            "/health",
            HandlerFn::new(|| async move { Ok::<_, WebError>(Json(json!({ "ok": true }))) }),
        );
        contributions.protected_routes = RouterContribution::from_router(router);
        Ok(contributions)
    }
}
