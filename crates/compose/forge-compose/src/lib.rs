//! Bundle / Profile composition (ADR-021).
//!
//! Aligns with DeepSeek Harness profile→bundle→patch-by-id composition:
//! start from an empty module row list, apply ordered bundle patches, then
//! profile overrides. Same `id` replaces the whole row.
//!
//! Capability catalog construction (ADR-022) also lives here — not in Kernel.

mod capability_catalog;
mod embedded;
mod error;
mod patch;
mod types;

pub use capability_catalog::{
    build_capability_catalog, preflight_capabilities, CapabilityCatalog, CapabilityCatalogEntry,
    CapabilityCatalogError, CapabilityCatalogInspect, CapabilityInspectEntry,
    CapabilityObservation, CAPABILITY_CATALOG_INSPECT_FORMAT,
};
pub use embedded::{
    load_resolved, load_resolved_with_catalog, resolve_embedded, select_profile_source,
    BundleSource, EmbeddedProfile, ProfileSource,
};
pub use error::{ComposeError, ComposeResult};
pub use patch::{
    apply_patches, apply_patches_keep_disabled, dump_profile, load_bundle_file, load_profile_file,
    preflight_module_kinds, preflight_profile, preflight_seams, resolve_from_parts,
    resolve_profile, resolve_with_catalog,
};
pub use types::{
    BundleManifest, CompileSection, HostKind, ModuleRow, PatchOp, ProfileManifest, ResolvedProfile,
};
