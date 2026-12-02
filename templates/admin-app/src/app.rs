//! Assemble the sample AdminRuntime and process entry helpers.

use crate::features::notes;
use forge_admin_runtime::{AdminRuntime, PermissionPolicy};
use std::sync::Arc;

/// Build a runtime with the sample `notes` resource registered.
pub fn build() -> Result<AdminRuntime<PermissionPolicy>, Box<dyn std::error::Error>> {
    let mut runtime = AdminRuntime::new(PermissionPolicy::new());
    runtime.register(notes::resource(), Arc::new(notes::store()))?;
    Ok(runtime)
}

/// Template entry used by `main`: register resources and print ids.
pub async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let _config = crate::config::load();
    let runtime = build()?;
    let ids: Vec<_> = runtime.resources().map(|r| r.id.clone()).collect();
    println!("admin-app resources={ids:?}");
    Ok(())
}
