//! Sample orders resource for the golden-path HTTP slice.
//!
//! ```ignore
//! use crate::resources::orders::{resource_def, register};
//! register(&mut admin_rt, provider);
//! // HTTP: .merge(mount_resource_crud::<PermissionPolicy>("/admin/orders", "orders"))
//! ```

use forge_admin_runtime::{AdminResourceSpec, ResourceDataProvider, ResourceDefinition};
use std::sync::Arc;

pub const RESOURCE_ID: &str = "orders";

pub fn resource_def() -> AdminResourceSpec {
    ResourceDefinition::new("orders", "orders.access")
        .action("create", "orders.create")
        .action("update", "orders.update")
        .action("delete", "orders.delete")
        .fields(["id", "title", "qty", "owner_id", "site"])
        .into_admin_spec()
}

pub fn register(
    runtime: &mut forge_admin_runtime::AdminRuntime<forge_admin_runtime::PermissionPolicy>,
    provider: Arc<dyn ResourceDataProvider>,
) {
    runtime
        .register(resource_def(), provider)
        .expect("register");
}

/// Columns for [`forge_admin_runtime::TableResourceProvider`] (Postgres path).
#[allow(dead_code)]
pub fn columns() -> [&'static str; 5] {
    ["id", "title", "qty", "owner_id", "site"]
}

#[allow(dead_code)]
pub fn table_name() -> &'static str {
    "orders"
}
