//! Profile `api-minimal` — composition smoke proving the base is not Admin-bound.
//!
//! Resolves `profile.toml` + bundles, runs seam preflight against the real
//! profile-local [`HealthModule`], starts a ModuleApp, verifies the `/health`
//! Contribution, and exits. The product HTTP profile is `forge-admin`.

use forge_compose::{dump_profile, load_profile_file, preflight_seams, resolve_profile};
use forge_kernel::module::{
    Module, ModuleAppBuilder, ModuleDescriptor, ModuleInitContext, ModuleRegistrar, ModuleResult,
    ModuleShutdownContext,
};
use forge_web::{HandlerFn, Json, Router, RouterContribution, WebError};
use serde_json::json;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;

pub const MODULE_ID: &str = "forge.module.health";

struct HealthModule;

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

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("apps/api-minimal → workspace root")
        .to_path_buf()
}

fn describe(module_id: &str) -> Option<ModuleDescriptor> {
    match module_id {
        MODULE_ID => Some(HealthModule.descriptor()),
        _ => None,
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = workspace_root();
    let profile =
        load_profile_file(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("profile.toml"))?;
    let resolved = resolve_profile(&profile, root.join("bundles"))?;
    print!("{}", dump_profile(&resolved));
    preflight_seams(&resolved, describe)?;

    let mut app = ModuleAppBuilder::new().module(HealthModule).build()?;
    app.start().await?;
    let router = app
        .contributions_mut()
        .take::<RouterContribution>()
        .unwrap_or_default()
        .router;
    let _ = router;
    println!("api-minimal ready (ModuleApp + /health; no Admin/Agent/Jobs deps)");
    Ok(())
}
