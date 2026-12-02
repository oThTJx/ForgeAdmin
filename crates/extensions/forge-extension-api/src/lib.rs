//! Stable extension contract: manifest, descriptors, preflight, and [`Extension`] trait.
//!
//! Core capability modules must not depend on this crate. Application business
//! extensions implement [`Extension`] and register through `forge-extension-host`.

pub mod contribution;
pub mod manifest;
pub mod preflight;

use forge_kernel::module::Module;

pub use contribution::{normalize_route_path, ContributionDescriptor, ContributionKind};
pub use manifest::{
    ApiVersionRange, ExtensionDependency, ExtensionId, ExtensionKind, ExtensionManifest,
    HealthCheckDefinition, ManifestError, EXTENSION_MANIFEST_SCHEMA_VERSION,
};
pub use preflight::{ExtensionPreflight, PreflightError, PreflightReport};

/// Extension = kernel [`Module`] plus declarative manifest metadata.
pub trait Extension: Module {
    fn manifest(&self) -> ExtensionManifest;

    /// Typed descriptors must match `manifest().contributions` exactly.
    fn descriptors(&self) -> Vec<ContributionDescriptor> {
        self.manifest().contributions
    }
}
