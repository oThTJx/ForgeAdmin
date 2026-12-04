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

pub fn describe(module_id: &str) -> Option<ModuleDescriptor> {
    (module_id == MODULE_ID).then(|| HealthModule.descriptor())
}

impl Module for HealthModule {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new(MODULE_ID).provides("http.health")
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
