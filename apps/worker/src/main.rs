//! Profile `worker` — jobs composition smoke; no HTTP listener and no Admin modules.

use forge_compose::{dump_profile, load_profile_file, preflight_seams, resolve_profile};
use forge_jobs::{JobEnvelope, JobQueue, MemoryJobQueue};
use forge_kernel::module::{
    Module, ModuleAppBuilder, ModuleDescriptor, ModuleInitContext, ModuleRegistrar, ModuleResult,
    ModuleShutdownContext,
};
use serde_json::json;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;

pub const MODULE_ID: &str = "forge.module.worker";

struct WorkerModule;

impl Module for WorkerModule {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new(MODULE_ID).provides("jobs.queue")
    }

    fn register(&self, _registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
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
        .expect("apps/worker → workspace root")
        .to_path_buf()
}

fn describe(module_id: &str) -> Option<ModuleDescriptor> {
    match module_id {
        MODULE_ID => Some(WorkerModule.descriptor()),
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

    let mut app = ModuleAppBuilder::new().module(WorkerModule).build()?;
    app.start().await?;

    let queue = MemoryJobQueue::new();
    queue
        .enqueue(JobEnvelope::new("demo.echo", json!({ "msg": "worker" })))
        .await?;
    let job = queue.dequeue().await?.expect("one job");
    println!("worker claimed {}", job.id);
    Ok(())
}
