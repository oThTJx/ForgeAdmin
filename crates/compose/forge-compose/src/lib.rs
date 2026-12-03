//! Bundle / Profile composition (ADR-021).
//!
//! Aligns with DeepSeek Harness profile→bundle→patch-by-id composition:
//! start from an empty module row list, apply ordered bundle patches, then
//! profile overrides. Same `id` replaces the whole row.

mod error;
mod patch;
mod types;

pub use error::{ComposeError, ComposeResult};
pub use patch::{
    apply_patches, dump_profile, load_bundle_file, load_profile_file, preflight_seams,
    resolve_profile,
};
pub use types::{
    BundleManifest, ModuleRow, PatchOp, ProfileManifest, ResolvedProfile,
};
