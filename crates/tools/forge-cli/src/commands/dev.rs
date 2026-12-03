//! `forge dev` — start configured process roles (scaffold).

use crate::error::{CliError, CliResult};
use std::env;
use std::fs;
use std::path::PathBuf;

/// Minimal roles manifest: JSON array of `{ "name", "command" }`.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct RoleSpec {
    pub name: String,
    pub command: Vec<String>,
}

pub fn load_roles(path: impl AsRef<std::path::Path>) -> CliResult<Vec<RoleSpec>> {
    let raw =
        fs::read_to_string(path.as_ref()).map_err(|e| CliError::Operational(e.to_string()))?;
    serde_json::from_str(&raw)
        .map_err(|e| CliError::Validation(format!("invalid roles manifest: {e}")))
}

pub fn run(manifest: Option<PathBuf>) -> CliResult<()> {
    let path = match manifest {
        Some(p) => p,
        None => {
            let cwd = env::current_dir().map_err(|e| CliError::Operational(e.to_string()))?;
            let candidate = cwd.join("forge.dev.json");
            if !candidate.is_file() {
                return Err(CliError::Usage(
                    "usage: forge dev [--manifest PATH] (default: ./forge.dev.json)".into(),
                ));
            }
            candidate
        }
    };
    let roles = load_roles(&path)?;
    if roles.is_empty() {
        return Err(CliError::Validation("roles manifest is empty".into()));
    }
    println!("forge dev: {} role(s) from {}", roles.len(), path.display());
    for role in &roles {
        if role.command.is_empty() {
            return Err(CliError::Validation(format!(
                "role `{}` has empty command",
                role.name
            )));
        }
        println!("  - {} => {:?}", role.name, role.command);
    }
    println!(
        "note: process supervision is not started in this milestone; use the listed commands locally"
    );
    Ok(())
}
