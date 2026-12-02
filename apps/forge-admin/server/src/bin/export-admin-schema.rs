//! Offline Admin schema export for shells / codegen.
//!
//! ```text
//! cargo run -p forge-admin-server --bin export-admin-schema -- packages/admin-spec/admin-schema.json
//! ```

use forge_admin_runtime::export_admin_schema;
use forge_admin_server::collect_host_admin_resources;
use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let path = env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("packages/admin-spec/admin-schema.json"));
    let resources = collect_host_admin_resources();
    match export_admin_schema(&path, &resources) {
        Ok(()) => {
            eprintln!(
                "wrote {} resource(s) to {}",
                resources.len(),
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
