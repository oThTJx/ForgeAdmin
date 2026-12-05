//! `forge inspect --json` — versioned Capability catalog projection.

use crate::error::{CliError, CliResult};
use forge_compose::{build_capability_catalog, CapabilityCatalog, CapabilityObservation};
use forge_kernel::core::ModuleId;

/// Build inspect JSON from the same catalog type used by Profile preflight.
pub fn catalog_json(
    module_ids: &[ModuleId],
    observations: Vec<CapabilityObservation>,
) -> CliResult<String> {
    let catalog = build_capability_catalog(module_ids, observations)
        .map_err(|e| CliError::Validation(e.to_string()))?;
    render_catalog(&catalog)
}

pub fn render_catalog(catalog: &CapabilityCatalog) -> CliResult<String> {
    let bytes = catalog
        .to_inspect_json()
        .map_err(|e| CliError::Operational(format!("inspect serialize: {e}")))?;
    String::from_utf8(bytes).map_err(|e| CliError::Operational(format!("inspect utf8: {e}")))
}

/// Empty-observation inspect for a Profile module id set (deterministic baseline).
pub fn empty_catalog_json(module_ids: &[&'static str]) -> CliResult<String> {
    let ids: Vec<ModuleId> = module_ids.iter().map(|id| ModuleId::new(id)).collect();
    catalog_json(&ids, Vec::new())
}
