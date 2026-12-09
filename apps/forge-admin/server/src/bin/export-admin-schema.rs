//! Offline Admin schema export for shells / codegen.
//!
//! ```text
//! cargo run -p forge-admin-server --bin export-admin-schema --features module-ai -- apps/forge-admin/web/src/spec/admin-schema.json
//! ```
//!
//! Include every Cargo feature that contributes Admin resources in the product
//! surface you are exporting (at least `module-ai` for the committed schema).

use forge_admin_runtime::export_admin_schema_with_slots;
use forge_admin_server::{collect_host_admin_resources, collect_host_ui_slots};
use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let path = env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("apps/forge-admin/web/src/spec/admin-schema.json"));
    let resources = collect_host_admin_resources();
    let slots = collect_host_ui_slots();
    match export_admin_schema_with_slots(&path, &resources, &slots) {
        Ok(()) => {
            eprintln!(
                "wrote {} resource(s) and {} slot(s) to {}",
                resources.len(),
                slots.len(),
                path.display()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("export-admin-schema failed: {e}");
            ExitCode::FAILURE
        }
    }
}
