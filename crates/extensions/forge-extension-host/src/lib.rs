//! Optional extension host. Kernel remains unaware of this crate.

mod catalog;

pub use catalog::ExtensionCatalog;

use forge_contracts::{PlatformVersion, PLATFORM_API_VERSION};
use forge_extension_api::{
    ContributionDescriptor, Extension, ExtensionManifest, ExtensionPreflight, PreflightError,
};
use forge_kernel::module::Module;
use std::sync::Arc;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ExtensionHostError {
    #[error(transparent)]
    Preflight(#[from] PreflightError),
}

struct Registered {
    module: Arc<dyn Module>,
    manifest: ExtensionManifest,
    descriptors: Vec<ContributionDescriptor>,
}

pub struct ExtensionHost {
    platform_version: PlatformVersion,
    extensions: Vec<Registered>,
}

impl ExtensionHost {
    pub fn new(platform_version: PlatformVersion) -> Self {
        Self {
            platform_version,
            extensions: Vec::new(),
        }
    }

    pub fn with_platform_defaults() -> Self {
        Self::new(PLATFORM_API_VERSION)
    }

    pub fn register(&mut self, extension: impl Extension + 'static) {
        let manifest = extension.manifest();
        let descriptors = extension.descriptors();
        self.extensions.push(Registered {
            module: Arc::new(extension),
            manifest,
            descriptors,
        });
    }

    pub fn preflight(self) -> Result<ExtensionCatalog, ExtensionHostError> {
        let mut check = ExtensionPreflight::new(self.platform_version);
        let mut modules: Vec<Arc<dyn Module>> = Vec::with_capacity(self.extensions.len());

        for entry in &self.extensions {
            verify_descriptor_match(
                entry.manifest.id.as_str(),
                &entry.manifest,
                &entry.descriptors,
            )?;
            check.register(entry.manifest.clone())?;
            modules.push(entry.module.clone());
        }

        let report = check.validate()?;
        Ok(ExtensionCatalog::new(modules, report.validated_extensions))
    }
}

fn verify_descriptor_match(
    extension_id: &str,
    manifest: &ExtensionManifest,
    descriptors: &[ContributionDescriptor],
) -> Result<(), PreflightError> {
    let mut expected: Vec<String> = manifest
        .contributions
        .iter()
        .map(|d| d.conflict_key())
        .collect();
    expected.sort();
    let mut actual: Vec<String> = descriptors.iter().map(|d| d.conflict_key()).collect();
    actual.sort();
    if expected != actual {
        return Err(PreflightError::ContributionMismatch {
            extension: extension_id.into(),
            detail: format!("manifest={expected:?} descriptors={actual:?}"),
        });
    }
    Ok(())
}
