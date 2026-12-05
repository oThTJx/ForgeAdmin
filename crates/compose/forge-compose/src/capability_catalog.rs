//! Single Capability catalog built from atomic Contribution observations.
//!
//! Lives in compose (not Kernel). Kernel remains free of `forge-contracts`.

use std::collections::{BTreeMap, BTreeSet};

use forge_contracts::capability::{
    CapabilityBinding, CapabilityDescriptor, CapabilityErrorCode,
};
use forge_kernel::core::ModuleId;
use serde::Serialize;

/// Versioned inspect document major for `forge inspect --json`.
pub const CAPABILITY_CATALOG_INSPECT_FORMAT: u32 = 1;

/// One Module-owned CapabilityBinding observation after contribution registration.
#[derive(Clone)]
pub struct CapabilityObservation {
    pub module_id: ModuleId,
    pub binding: CapabilityBinding,
}

/// Sorted Capability catalog (by capability id).
#[derive(Clone, Debug)]
pub struct CapabilityCatalog {
    entries: Vec<CapabilityCatalogEntry>,
}

/// One catalog row.
#[derive(Clone, Debug)]
pub struct CapabilityCatalogEntry {
    pub module_id: ModuleId,
    pub binding: CapabilityBinding,
}

impl CapabilityCatalogEntry {
    pub fn capability_id(&self) -> &str {
        self.binding.descriptor().id.as_str()
    }
}

impl CapabilityCatalog {
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &CapabilityCatalogEntry> {
        self.entries.iter()
    }

    pub fn get(&self, capability_id: &str) -> Option<&CapabilityCatalogEntry> {
        self.entries
            .iter()
            .find(|e| e.capability_id() == capability_id)
    }

    /// Deterministic inspect projection of the same catalog objects (no invokers).
    pub fn inspect(&self) -> CapabilityCatalogInspect {
        CapabilityCatalogInspect {
            format_version: CAPABILITY_CATALOG_INSPECT_FORMAT,
            capabilities: self
                .entries
                .iter()
                .map(|e| CapabilityInspectEntry {
                    module_id: e.module_id.as_str().to_string(),
                    descriptor: e.binding.descriptor().clone(),
                })
                .collect(),
        }
    }

    /// Serialize [`Self::inspect`] as stable JSON bytes.
    pub fn to_inspect_json(&self) -> Result<Vec<u8>, serde_json::Error> {
        serde_json::to_vec_pretty(&self.inspect())
    }
}

/// Versioned inspect document consumed by `forge inspect --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CapabilityCatalogInspect {
    pub format_version: u32,
    pub capabilities: Vec<CapabilityInspectEntry>,
}

/// One inspect row: Module ownership + descriptor (invoker omitted).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CapabilityInspectEntry {
    pub module_id: String,
    pub descriptor: CapabilityDescriptor,
}

/// Catalog construction / preflight error.
#[derive(Debug)]
pub enum CapabilityCatalogError {
    Code(CapabilityErrorCode, String),
    Invalid(String),
}

impl std::fmt::Display for CapabilityCatalogError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Code(code, message) => write!(f, "{}: {message}", code.as_code()),
            Self::Invalid(message) => write!(f, "CAPABILITY_CATALOG_INVALID: {message}"),
        }
    }
}

impl std::error::Error for CapabilityCatalogError {}

impl CapabilityCatalogError {
    fn code(code: CapabilityErrorCode, message: impl Into<String>) -> Self {
        Self::Code(code, message.into())
    }
}

/// Build the single Capability catalog from atomic observations.
///
/// Observations are sorted by capability id for deterministic output. Duplicate
/// ids, unknown owners, owner conflicts, and incompatible versions fail closed.
pub fn build_capability_catalog(
    module_ids: &[ModuleId],
    observations: impl IntoIterator<Item = CapabilityObservation>,
) -> Result<CapabilityCatalog, CapabilityCatalogError> {
    let allowed: BTreeSet<&str> = module_ids.iter().map(|id| id.as_str()).collect();
    let mut by_id: BTreeMap<String, CapabilityCatalogEntry> = BTreeMap::new();

    let mut ordered: Vec<CapabilityObservation> = observations.into_iter().collect();
    ordered.sort_by(|a, b| {
        a.binding
            .descriptor()
            .id
            .cmp(&b.binding.descriptor().id)
            .then_with(|| a.module_id.as_str().cmp(b.module_id.as_str()))
    });

    for obs in ordered {
        let cap_id = obs.binding.descriptor().id.clone();
        let version = obs.binding.descriptor().version.clone();
        let owner = obs.module_id.as_str();

        if !allowed.contains(owner) {
            return Err(CapabilityCatalogError::code(
                CapabilityErrorCode::Unknown,
                format!(
                    "capability `{cap_id}` owner `{owner}` is not in the Profile module set"
                ),
            ));
        }

        if let Some(existing) = by_id.get(&cap_id) {
            let existing_owner = existing.module_id.as_str();
            if existing_owner != owner {
                return Err(CapabilityCatalogError::code(
                    CapabilityErrorCode::OwnerConflict,
                    format!(
                        "capability `{cap_id}` claimed by `{existing_owner}` and `{owner}`"
                    ),
                ));
            }
            let existing_version = &existing.binding.descriptor().version;
            if existing_version != &version {
                return Err(CapabilityCatalogError::code(
                    CapabilityErrorCode::VersionIncompatible,
                    format!(
                        "capability `{cap_id}` version conflict: {existing_version} vs {version}"
                    ),
                ));
            }
            return Err(CapabilityCatalogError::code(
                CapabilityErrorCode::Duplicate,
                format!("duplicate capability id `{cap_id}` from module `{owner}`"),
            ));
        }

        by_id.insert(
            cap_id,
            CapabilityCatalogEntry {
                module_id: obs.module_id,
                binding: obs.binding,
            },
        );
    }

    Ok(CapabilityCatalog {
        entries: by_id.into_values().collect(),
    })
}

/// Profile capability preflight: build catalog then require listed capability ids.
///
/// Intended to run after Contribution registration and before migrations / listener bind.
pub fn preflight_capabilities(
    module_ids: &[ModuleId],
    observations: impl IntoIterator<Item = CapabilityObservation>,
    required_capability_ids: &[&str],
) -> Result<CapabilityCatalog, CapabilityCatalogError> {
    let catalog = build_capability_catalog(module_ids, observations)?;
    for required in required_capability_ids {
        if catalog.get(required).is_none() {
            return Err(CapabilityCatalogError::code(
                CapabilityErrorCode::Unknown,
                format!("required capability `{required}` is absent from the catalog"),
            ));
        }
    }
    Ok(catalog)
}
