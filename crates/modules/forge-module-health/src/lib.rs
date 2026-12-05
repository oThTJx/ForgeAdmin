//! Minimal health Module used by non-Admin Profiles.

use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleRegistrar, ModuleResult,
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

forge_kernel::forge_module_registration!(
    MODULE_ID,
    catalog_descriptor,
    |_| Ok(std::sync::Arc::new(HealthModule) as std::sync::Arc<dyn Module>)
);

pub fn describe(module_id: &str) -> Option<ModuleDescriptor> {
    (module_id == MODULE_ID).then(catalog_descriptor)
}

impl Module for HealthModule {
    fn descriptor(&self) -> ModuleDescriptor {
        catalog_descriptor()
    }

    fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        let router = Router::new().get(
            "/health",
            HandlerFn::new(|| async move { Ok::<_, WebError>(Json(json!({ "ok": true }))) }),
        );
        registrar.contribute_merge(RouterContribution::from_router(router), |dst, src| {
            dst.merge(src)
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
