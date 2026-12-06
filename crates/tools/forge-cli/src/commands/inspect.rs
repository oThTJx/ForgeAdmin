//! `forge inspect --json` — versioned startup-graph projection (Plan 3B Task 2).

use crate::error::{CliError, CliResult};
use forge_compose::{
    build_capability_catalog, CapabilityCatalog, CapabilityCatalogInspect, CapabilityObservation,
};
use forge_kernel::core::ModuleId;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Major of the full inspect document (profile/modules/seams/capabilities/…).
pub const INSPECT_SCHEMA_VERSION: u32 = 1;

/// Frozen code when a consumer receives an unsupported inspect major.
pub const INSPECT_SCHEMA_VERSION_UNSUPPORTED: &str = "INSPECT_SCHEMA_VERSION_UNSUPPORTED";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InspectDocument {
    pub inspect_schema_version: u32,
    pub profile: InspectProfile,
    pub modules: Vec<InspectModule>,
    pub seams: Vec<InspectSeam>,
    pub capabilities: Vec<Value>,
    pub projections: Vec<Value>,
    pub diagnostics: Vec<InspectDiagnostic>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct InspectProfile {
    pub name: String,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InspectModule {
    pub id: String,
    pub enable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InspectSeam {
    pub name: String,
    pub provider: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InspectDiagnostic {
    pub code: String,
    pub message: String,
}

/// Reject unsupported inspect majors (fail closed; do not guess).
pub fn require_inspect_major(version: u32) -> CliResult<()> {
    if version != INSPECT_SCHEMA_VERSION {
        return Err(CliError::IncompatibleState(format!(
            "{INSPECT_SCHEMA_VERSION_UNSUPPORTED}: got {version}, support {INSPECT_SCHEMA_VERSION}"
        )));
    }
    Ok(())
}

/// Parse inspect JSON and reject unknown majors.
pub fn parse_inspect_json(raw: &str) -> CliResult<InspectDocument> {
    let doc: InspectDocument = serde_json::from_str(raw)
        .map_err(|e| CliError::Validation(format!("inspect json: {e}")))?;
    require_inspect_major(doc.inspect_schema_version)?;
    Ok(doc)
}

/// Build the versioned inspect document from the same catalog type as preflight.
pub fn build_inspect_document(
    profile_name: &str,
    profile_kind: &str,
    module_rows: &[(String, bool)],
    seams: &[(String, String)],
    catalog: &CapabilityCatalog,
    diagnostics: Vec<InspectDiagnostic>,
) -> CliResult<InspectDocument> {
    let mut modules: Vec<InspectModule> = module_rows
        .iter()
        .map(|(id, enable)| InspectModule {
            id: id.clone(),
            enable: *enable,
        })
        .collect();
    modules.sort_by(|a, b| a.id.cmp(&b.id));

    let mut seams: Vec<InspectSeam> = seams
        .iter()
        .map(|(name, provider)| InspectSeam {
            name: name.clone(),
            provider: provider.clone(),
        })
        .collect();
    seams.sort_by(|a, b| a.name.cmp(&b.name).then(a.provider.cmp(&b.provider)));

    let catalog_inspect: CapabilityCatalogInspect = catalog.inspect();
    let mut capabilities = Vec::with_capacity(catalog_inspect.capabilities.len());
    for entry in catalog_inspect.capabilities {
        capabilities.push(
            serde_json::to_value(entry)
                .map_err(|e| CliError::Operational(format!("capability inspect: {e}")))?,
        );
    }

    let mut diagnostics = diagnostics;
    diagnostics.sort_by(|a, b| a.code.cmp(&b.code).then(a.message.cmp(&b.message)));

    Ok(InspectDocument {
        inspect_schema_version: INSPECT_SCHEMA_VERSION,
        profile: InspectProfile {
            name: profile_name.to_string(),
            kind: profile_kind.to_string(),
        },
        modules,
        seams,
        capabilities,
        projections: Vec::new(),
        diagnostics,
    })
}

pub fn render_document(doc: &InspectDocument) -> CliResult<String> {
    serde_json::to_string_pretty(doc)
        .map_err(|e| CliError::Operational(format!("inspect serialize: {e}")))
}

/// Build inspect JSON from catalog observations (same objects as Profile preflight).
pub fn catalog_json(
    module_ids: &[ModuleId],
    observations: Vec<CapabilityObservation>,
) -> CliResult<String> {
    let catalog = build_capability_catalog(module_ids, observations)
        .map_err(|e| CliError::Validation(e.to_string()))?;
    let rows: Vec<(String, bool)> = module_ids
        .iter()
        .map(|id| (id.as_str().to_string(), true))
        .collect();
    let doc = build_inspect_document("workspace", "admin", &rows, &[], &catalog, Vec::new())?;
    render_document(&doc)
}

/// Empty-observation inspect for a Profile module id set (deterministic baseline).
pub fn empty_catalog_json(module_ids: &[&'static str]) -> CliResult<String> {
    let ids: Vec<ModuleId> = module_ids.iter().map(|id| ModuleId::new(id)).collect();
    catalog_json(&ids, Vec::new())
}

/// Workspace inspect: Contribution observations from linked Modules that can
/// register without host slots (distribution memory + analytics Query caps).
///
/// Same `CapabilityCatalog` type as host preflight — not a second hand-written map.
pub fn workspace_catalog_json() -> CliResult<String> {
    use forge_analytics::{AnalyticsCapabilitySet, AnalyticsRegistry};
    use forge_compose::CapabilityObservation;
    use forge_contracts::capability::CapabilityContribution;
    use forge_kernel::module::ModuleAppBuilder;
    use forge_module_distribution::DistributionModule;
    use std::sync::Arc;

    const DISTRIBUTION_ID: &str = "forge.module.distribution";

    let app = ModuleAppBuilder::new()
        .module(DistributionModule::memory())
        .build()
        .map_err(|e| CliError::Operational(format!("inspect ModuleApp: {e}")))?;

    let mut observations: Vec<CapabilityObservation> = app
        .contributions()
        .get::<CapabilityContribution>()
        .map(|c| {
            c.entries()
                .iter()
                .map(|e| CapabilityObservation {
                    module_id: e.module_id.clone(),
                    binding: e.binding.clone(),
                })
                .collect()
        })
        .unwrap_or_default();

    let analytics = Arc::new(AnalyticsCapabilitySet::new(AnalyticsRegistry::new()));
    let analytics_caps = CapabilityContribution::try_new(
        ModuleId::new("forge.runtime.analytics"),
        analytics.bindings(),
    )
    .map_err(|e| CliError::Validation(e.to_string()))?;
    observations.extend(
        analytics_caps
            .entries()
            .iter()
            .map(|e| CapabilityObservation {
                module_id: e.module_id.clone(),
                binding: e.binding.clone(),
            }),
    );

    let module_ids = [
        ModuleId::new("forge.module.system"),
        ModuleId::new("forge.module.task"),
        ModuleId::new("forge.module.storage"),
        ModuleId::new("forge.module.messaging"),
        ModuleId::new("forge.module.orders"),
        ModuleId::new("forge.module.crm"),
        ModuleId::new(DISTRIBUTION_ID),
        ModuleId::new("forge.runtime.analytics"),
    ];

    let dist = DistributionModule::catalog_descriptor();
    let seams: Vec<(String, String)> = dist
        .provides
        .iter()
        .map(|s| (s.clone(), DISTRIBUTION_ID.to_string()))
        .collect();

    let catalog = build_capability_catalog(&module_ids, observations)
        .map_err(|e| CliError::Validation(e.to_string()))?;
    let rows: Vec<(String, bool)> = module_ids
        .iter()
        .map(|id| (id.as_str().to_string(), true))
        .collect();
    let doc = build_inspect_document("workspace", "admin", &rows, &seams, &catalog, Vec::new())?;
    render_document(&doc)
}

/// Legacy capability-only render (kept for callers that need raw catalog inspect).
pub fn render_catalog(catalog: &CapabilityCatalog) -> CliResult<String> {
    let bytes = catalog
        .to_inspect_json()
        .map_err(|e| CliError::Operational(format!("inspect serialize: {e}")))?;
    String::from_utf8(bytes).map_err(|e| CliError::Operational(format!("inspect utf8: {e}")))
}
