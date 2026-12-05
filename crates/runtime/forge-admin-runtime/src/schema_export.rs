//! Deterministic Admin schema artifact export (build-time / offline).

use forge_contracts::admin::{
    AdminResourceSpec, AdminSpecError, AdminSpecResult, UiSlotSpec, ADMIN_SPEC_VERSION,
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
    /// Additive UI slots (empty when no Module contributed mounts).
    #[serde(default)]
    pub slots: Vec<UiSlotSpec>,
}

/// Build a sorted, checksummed schema artifact from resource specs.
pub fn build_admin_schema(resources: &[AdminResourceSpec]) -> AdminSchemaArtifact {
    build_admin_schema_with_slots(resources, &[])
}

/// Build schema including additive UI slots (Plan 2).
pub fn build_admin_schema_with_slots(
    resources: &[AdminResourceSpec],
    slots: &[UiSlotSpec],
) -> AdminSchemaArtifact {
    let mut resources: Vec<AdminResourceSpec> = resources.to_vec();
    resources.sort_by(|a, b| a.id.cmp(&b.id));
    for resource in &mut resources {
        resource.fields.sort_by(|a, b| a.key.cmp(&b.key));
        resource.filters.sort_by(|a, b| a.key.cmp(&b.key));
        resource.relations.sort_by(|a, b| a.name.cmp(&b.name));
        resource.actions.sort_by(|a, b| a.name.cmp(&b.name));
        resource.scopes.sort_by(|a, b| a.key.cmp(&b.key));
        resource.slots.sort_by(|a, b| {
            a.slot
                .cmp(&b.slot)
                .then(a.order.cmp(&b.order))
                .then(a.component_key.cmp(&b.component_key))
        });
    }
    let mut slots: Vec<UiSlotSpec> = slots.to_vec();
    slots.sort_by(|a, b| {
        a.slot
            .cmp(&b.slot)
            .then(a.order.cmp(&b.order))
            .then(a.component_key.cmp(&b.component_key))
    });
    let body = json!({
        "schema_version": ADMIN_SPEC_VERSION,
        "resources": resources,
        "slots": slots,
    });
    let checksum = checksum_of(&body);
    AdminSchemaArtifact {
        schema_version: ADMIN_SPEC_VERSION,
        checksum,
        resources,
        slots,
    }
}

/// Serialize the artifact as pretty JSON.
pub fn admin_schema_json(resources: &[AdminResourceSpec]) -> AdminSpecResult<String> {
    admin_schema_json_with_slots(resources, &[])
}

pub fn admin_schema_json_with_slots(
    resources: &[AdminResourceSpec],
    slots: &[UiSlotSpec],
) -> AdminSpecResult<String> {
    let artifact = build_admin_schema_with_slots(resources, slots);
    serde_json::to_string_pretty(&artifact).map_err(|e| AdminSpecError::Io(e.to_string()))
}

/// Write the canonical schema artifact to `path`.
pub fn export_admin_schema(
    path: impl AsRef<Path>,
    resources: &[AdminResourceSpec],
) -> AdminSpecResult<()> {
    export_admin_schema_with_slots(path, resources, &[])
}

pub fn export_admin_schema_with_slots(
    path: impl AsRef<Path>,
    resources: &[AdminResourceSpec],
    slots: &[UiSlotSpec],
) -> AdminSpecResult<()> {
    let json = admin_schema_json_with_slots(resources, slots)?;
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
