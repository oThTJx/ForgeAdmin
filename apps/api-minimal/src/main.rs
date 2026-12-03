//! Profile `api-minimal` — thin host proving the base is not Admin-bound.
//!
//! Resolves `profile.toml` + bundles, runs seam preflight with lightweight
//! descriptors, then mounts a health router only.
//! Cargo deps intentionally omit Admin/Agent/Jobs runtimes (no `crates/modules/*`).

use forge_compose::{
    dump_profile, load_profile_file, preflight_seams, resolve_profile,
};
use forge_kernel::module::ModuleDescriptor;
use forge_web::{HandlerFn, Json, Router, WebError};
use serde_json::json;
use std::path::PathBuf;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("apps/api-minimal → workspace root")
        .to_path_buf()
}

fn describe(module_id: &str) -> Option<ModuleDescriptor> {
    // Profile-local stub catalog: proves compose preflight without linking Admin modules.
    match module_id {
        "forge.module.system" => Some(
            ModuleDescriptor::new("forge.module.system").provides("admin.system"),
        ),
        _ => None,
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = workspace_root();
    let profile = load_profile_file(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("profile.toml"),
    )?;
    let resolved = resolve_profile(&profile, root.join("bundles"))?;
    print!("{}", dump_profile(&resolved));
    preflight_seams(&resolved, describe)?;

    let _router = Router::new().get(
        "/health",
        HandlerFn::new(|| async move { Ok::<_, WebError>(Json(json!({ "ok": true }))) }),
    );
    println!("api-minimal ready (no Admin/Agent/Jobs/Workflow deps)");
    Ok(())
}
