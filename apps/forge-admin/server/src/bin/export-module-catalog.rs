//! Offline Module catalog export for tooling gates (ADR-030 / W1a).
//!
//! Emits JSON `{id, module_kind, hosts}` from the feature-gated host registry
//! descriptors. No checked-in second catalog and no `modules.toml` kind mirror.
//!
//! ```text
//! cargo run -p forge-admin-server --bin export-module-catalog --all-features
//! cargo run -p forge-admin-server --bin export-module-catalog --all-features -- /tmp/catalog.json
//! ```

use forge_admin_server::module_registry;
use serde_json::{json, Value};
use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let out_path = env::args().nth(1).map(PathBuf::from);

    let mut rows: Vec<Value> = Vec::new();
    for id in module_registry::ids() {
        let Some(entry) = module_registry::entry(id) else {
            eprintln!("export-module-catalog: missing registry entry for {id}");
            return ExitCode::FAILURE;
        };
        let descriptor = (entry.descriptor)();
        if let Err(e) = descriptor.validate() {
            eprintln!("export-module-catalog: {id}: {e}");
            return ExitCode::FAILURE;
        }
        rows.push(json!({
            "id": descriptor.id.as_str(),
            "module_kind": descriptor.module_kind.as_str(),
            "hosts": descriptor
                .hosts
                .iter()
                .map(|h| h.as_str())
                .collect::<Vec<_>>(),
        }));
    }

    let body = match serde_json::to_string_pretty(&rows) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("export-module-catalog failed: {e}");
            return ExitCode::FAILURE;
        }
    };

    match out_path {
        Some(path) => {
            if let Err(e) = fs::write(&path, format!("{body}\n")) {
                eprintln!("export-module-catalog: write {}: {e}", path.display());
                return ExitCode::FAILURE;
            }
            eprintln!("wrote {} module(s) to {}", rows.len(), path.display());
            ExitCode::SUCCESS
        }
        None => {
            if let Err(e) = writeln!(io::stdout(), "{body}") {
                eprintln!("export-module-catalog: write failed: {e}");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
    }
}
