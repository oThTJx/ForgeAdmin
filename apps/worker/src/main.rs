//! Profile `worker` — jobs queue only; no HTTP listener.

use forge_compose::{
    dump_profile, load_profile_file, preflight_seams, resolve_profile,
};
use forge_jobs::{JobEnvelope, JobQueue, MemoryJobQueue};
use forge_kernel::module::ModuleDescriptor;
use serde_json::json;
use std::path::PathBuf;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("apps/worker → workspace root")
        .to_path_buf()
}

fn describe(module_id: &str) -> Option<ModuleDescriptor> {
    match module_id {
        "forge.module.task" => Some(
            ModuleDescriptor::new("forge.module.task")
                .provides("admin.task")
                // Worker profile does not mount system; treat task as self-contained for smoke.
                .provides("jobs.queue"),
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

    let queue = MemoryJobQueue::new();
    queue
        .enqueue(JobEnvelope::new("demo.echo", json!({ "msg": "worker" })))
        .await?;
    let job = queue.dequeue().await?.expect("one job");
    println!("worker claimed {}", job.id);
    Ok(())
}
