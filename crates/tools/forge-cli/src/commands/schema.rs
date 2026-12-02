//! `forge schema export` — deterministic Admin schema JSON.

use crate::error::{CliError, CliResult};
use forge_admin_runtime::{export_admin_schema, notes_resource, AdminResourceSpec};
use std::path::Path;

pub fn sample_resources() -> Vec<AdminResourceSpec> {
    vec![
        notes_resource(),
        AdminResourceSpec::new("demo", "demo.access")
            .named_action("create", "demo.create")
            .text_fields(["id", "title"]),
    ]
}

pub fn export_to(path: impl AsRef<Path>, resources: &[AdminResourceSpec]) -> CliResult<()> {
    export_admin_schema(path, resources).map_err(|e| CliError::Operational(e.to_string()))
}

pub fn run(path: &str) -> CliResult<()> {
    if path.trim().is_empty() {
        return Err(CliError::Usage(
            "usage: forge schema export <path>".into(),
        ));
    }
    export_to(path, &sample_resources())?;
    println!("wrote {path}");
    Ok(())
}
