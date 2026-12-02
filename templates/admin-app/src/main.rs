//! Thin Admin host template: register notes + print resource ids.
//!
//! Full product hosts wire `forge_web::UrlGenerator` after router assembly and
//! validate optional `FORGE_PUBLIC_URL` at config load (see forge-admin-server).

use forge_admin_runtime::{notes_resource, AdminRuntime, MemoryNotesStore, PermissionPolicy};
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut runtime = AdminRuntime::new(PermissionPolicy::new());
    runtime.register(notes_resource(), Arc::new(MemoryNotesStore::new()))?;
    let ids: Vec<_> = runtime.resources().map(|r| r.id.clone()).collect();
    println!("admin-app resources={ids:?}");
    Ok(())
}
