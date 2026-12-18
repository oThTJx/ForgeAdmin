//! Minimal health Module used by non-Admin Profiles.

use axum::routing::get;
use axum::{Json, Router};
use forge_assembly::{ContributedModule, ModuleContributions};
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleResult, ModuleShutdownContext,
};
use forge_web_axum::{RouteCatalog, RouterContribution, WebError};
use http::Method;
use serde_json::json;
use std::future::Future;
use std::pin::Pin;

pub const MODULE_ID: &str = "forge.module.health";

#[derive(Debug, Default, Clone, Copy)]
pub struct HealthModule;

/// Catalog / preflight descriptor (same body as [`Module::descriptor`]).
pub fn catalog_descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(MODULE_ID)
        .module_kind(forge_kernel::module::ModuleKind::Internal)
        .try_version(env!("CARGO_PKG_VERSION"))
        .expect("CARGO_PKG_VERSION must be valid semver")
        .provides("http.health")
}

pub fn build() -> ModuleResult<std::sync::Arc<dyn ContributedModule>> {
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

async fn health() -> Result<Json<serde_json::Value>, WebError> {
    Ok(Json(json!({ "ok": true })))
}

impl ContributedModule for HealthModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        let catalog = RouteCatalog::new().route(Method::GET, "/health");
        let router = Router::new().route("/health", get(health));
        Ok(ModuleContributions {
            protected_routes: RouterContribution::new(router, catalog),
            ..ModuleContributions::default()
        })
    }
}
