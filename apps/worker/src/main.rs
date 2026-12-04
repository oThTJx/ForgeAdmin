//! Profile `worker` — jobs composition smoke; no HTTP listener and no Admin modules.

use forge_compose::{dump_profile, load_profile_file, preflight_seams, resolve_profile};
use forge_jobs::{JobEnvelope, JobPrincipal, JobQueue, JobRegistry, JobWorker, MemoryJobQueue};
use forge_kernel::module::ModuleAppBuilder;
use forge_module_worker::{describe, WorkerModule};
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("apps/worker → workspace root")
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

    let mut app = ModuleAppBuilder::new().module(WorkerModule).build()?;
    app.start().await?;
    let handlers = app
        .contributions_mut()
        .take::<forge_jobs::JobHandlerContribution>()
        .unwrap_or_default();
    let mut registry = JobRegistry::new();
    for entry in handlers.entries {
        registry.register(entry.definition, entry.handler);
    }

    let queue = Arc::new(MemoryJobQueue::new());
    queue
        .enqueue(JobEnvelope::new("demo.echo", json!({ "msg": "worker" })))
        .await?;
    let worker = JobWorker::new(registry, queue);
    let principal = JobPrincipal::new("profile.worker", ["task.run"]);
    let outcome = worker
        .run_once(&principal)
        .await
        .ok_or("worker did not claim demo.echo")?;
    println!("worker handled {outcome:?}");
    Ok(())
}
