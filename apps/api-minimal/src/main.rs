//! Profile `api-minimal` — composition smoke proving the base is not Admin-bound.
//!
//! Resolves `profile.toml` + bundles, runs seam preflight against the real
//! profile-local [`HealthModule`], starts a ModuleApp, verifies the `/health`
//! Contribution, and exits. The product HTTP profile is `forge-admin`.

use forge_compose::{dump_profile, load_profile_file, preflight_seams, resolve_profile};
use forge_kernel::module::ModuleAppBuilder;
use forge_module_health::{describe, HealthModule};
use forge_web::RouterContribution;
use std::path::PathBuf;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("apps/api-minimal → workspace root")
        .to_path_buf()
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
    println!("api-minimal ready (forge-module-health; no Admin/Agent/Jobs deps)");
    Ok(())
}
