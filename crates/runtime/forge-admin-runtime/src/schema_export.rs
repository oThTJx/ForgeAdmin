//! Deterministic Admin schema artifact export (build-time / offline).

use forge_contracts::admin::{
    AdminResourceSpec, AdminSpecError, AdminSpecResult, ADMIN_SPEC_VERSION,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;

/// Canonical Admin schema snapshot for shells / codegen.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AdminSchemaArtifact {
    pub schema_version: u32,
    pub checksum: String,
    pub resources: Vec<AdminResourceSpec>,
}

/// Build a sorted, checksummed schema artifact from resource specs.
pub fn build_admin_schema(resources: &[AdminResourceSpec]) -> AdminSchemaArtifact {
    let mut resources: Vec<AdminResourceSpec> = resources.to_vec();
    resources.sort_by(|a, b| a.id.cmp(&b.id));
    for resource in &mut resources {
        resource.fields.sort_by(|a, b| a.key.cmp(&b.key));
        resource.filters.sort_by(|a, b| a.key.cmp(&b.key));
        resource.relations.sort_by(|a, b| a.name.cmp(&b.name));
        resource.actions.sort_by(|a, b| a.name.cmp(&b.name));
        resource.scopes.sort_by(|a, b| a.key.cmp(&b.key));
    }
    let body = json!({
        "schema_version": ADMIN_SPEC_VERSION,
        "resources": resources,
    });
    let checksum = checksum_of(&body);
    AdminSchemaArtifact {
        schema_version: ADMIN_SPEC_VERSION,
        checksum,
        resources,
    }
}

/// Serialize the artifact as pretty JSON.
pub fn admin_schema_json(resources: &[AdminResourceSpec]) -> AdminSpecResult<String> {
    let artifact = build_admin_schema(resources);
    serde_json::to_string_pretty(&artifact).map_err(|e| AdminSpecError::Io(e.to_string()))
}

/// Write the canonical schema artifact to `path`.
pub fn export_admin_schema(
    path: impl AsRef<Path>,
    resources: &[AdminResourceSpec],
) -> AdminSpecResult<()> {
    let json = admin_schema_json(resources)?;
    if let Some(parent) = path.as_ref().parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| AdminSpecError::Io(e.to_string()))?;
        }
    }
    fs::write(path, format!("{json}\n")).map_err(|e| AdminSpecError::Io(e.to_string()))
}

fn checksum_of(value: &Value) -> String {
    let bytes = serde_json::to_vec(value).unwrap_or_default();
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}
