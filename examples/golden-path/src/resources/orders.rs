//! Sample orders resource for the golden-path HTTP slice.

use forge_admin_runtime::{AdminResourceSpec, ResourceDataProvider};
use std::sync::Arc;

pub const RESOURCE_ID: &str = "orders";

pub fn resource_def() -> AdminResourceSpec {
    AdminResourceSpec::new("orders", "orders.access")
        .named_action("create", "orders.create")
        .named_action("update", "orders.update")
        .named_action("delete", "orders.delete")
        .text_fields(["id", "title", "qty", "owner_id", "site"])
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
