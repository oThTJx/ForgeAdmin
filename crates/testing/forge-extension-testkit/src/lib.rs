//! Static extension harness and packaging (Plan 06 Task 2).

pub mod assertions;
pub mod packaging;

use forge_contracts::admin::AdminResourceSpec;
use forge_contracts::{PlatformVersion, PLATFORM_API_VERSION};
use forge_extension_api::{
    ApiVersionRange, ContributionDescriptor, ContributionKind, ExtensionManifest,
    ExtensionPreflight, PreflightError,
};
use packaging::ExtensionPackage;
use std::collections::BTreeSet;
use thiserror::Error;

pub use packaging::package_extension;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum HarnessError {
    #[error("{code}: {detail}")]
    Failed { code: &'static str, detail: String },
}

impl HarnessError {
    pub fn failed(code: &'static str, detail: impl Into<String>) -> Self {
        Self::Failed {
            code,
            detail: detail.into(),
        }
    }
}

pub type HarnessResult<T> = Result<T, HarnessError>;

/// Static validation context for one extension under test.
#[derive(Debug, Clone)]
pub struct ExtensionHarness {
    pub platform_version: PlatformVersion,
    pub manifest: ExtensionManifest,
    pub resources: Vec<AdminResourceSpec>,
    /// Declared OpenAPI operation ids or route keys the host actually exposes.
    pub openapi_routes: BTreeSet<String>,
    pub package_checksum: Option<String>,
}

impl ExtensionHarness {
    pub fn new(manifest: ExtensionManifest) -> Self {
        Self {
            platform_version: PLATFORM_API_VERSION,
            manifest,
            resources: Vec::new(),
            openapi_routes: BTreeSet::new(),
            package_checksum: None,
        }
    }

    pub fn with_platform(mut self, version: PlatformVersion) -> Self {
        self.platform_version = version;
        self
    }

    pub fn with_resources(mut self, resources: Vec<AdminResourceSpec>) -> Self {
        self.resources = resources;
        self
    }

    pub fn with_openapi_routes(
        mut self,
        routes: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.openapi_routes = routes.into_iter().map(Into::into).collect();
        self
    }

    pub fn with_package_checksum(mut self, checksum: impl Into<String>) -> Self {
        self.package_checksum = Some(checksum.into());
        self
    }

    pub fn manifest_valid(&self) -> HarnessResult<()> {
        self.manifest
            .validate()
            .map_err(|e| HarnessError::failed("manifest_invalid", e.to_string()))?;

        let mut preflight = ExtensionPreflight::new(self.platform_version);
        preflight
            .register(self.manifest.clone())
            .map_err(map_preflight)?;
        preflight.validate().map_err(map_preflight)?;
        Ok(())
    }

    pub fn contributions_valid(&self) -> HarnessResult<()> {
        self.manifest_valid()?;

        let caps: BTreeSet<&str> = self.manifest.capabilities.iter().map(String::as_str).collect();
        if !caps.is_empty() {
            for contrib in &self.manifest.contributions {
                let required = contrib.kind.required_capability();
                if !caps.contains(required) {
                    return Err(HarnessError::failed(
                        "missing_capability",
                        format!(
                            "contribution {} needs capability `{required}`",
                            contrib.conflict_key()
                        ),
                    ));
                }
            }
        }

        let mut resource_keys = BTreeSet::new();
        for contrib in &self.manifest.contributions {
            if contrib.kind == ContributionKind::Resource
                && !resource_keys.insert(contrib.key.clone())
            {
                return Err(HarnessError::failed(
                    "duplicate_resource",
                    format!("resource contribution `{}` declared twice", contrib.key),
                ));
            }
        }

        // Spec ids must also be unique within the harness.
        let mut seen_specs = BTreeSet::new();
        for spec in &self.resources {
            if !seen_specs.insert(spec.id.clone()) {
                return Err(HarnessError::failed(
                    "duplicate_resource",
                    format!("resource spec `{}` declared twice", spec.id),
                ));
            }
        }

        Ok(())
    }

    pub fn conformance(&self) -> HarnessResult<()> {
        self.contributions_valid()?;

        let known: BTreeSet<String> = self.resources.iter().map(|r| r.id.clone()).collect();
        for spec in &self.resources {
            spec.validate_in(&known).map_err(|e| {
                HarnessError::failed(
                    "broken_relation",
                    format!("resource `{}`: {e}", spec.id),
                )
            })?;
        }

        for contrib in &self.manifest.contributions {
            if contrib.kind == ContributionKind::OpenApi
                && !self.openapi_routes.contains(&contrib.key)
            {
                return Err(HarnessError::failed(
                    "missing_openapi_route",
                    format!("OpenAPI contribution `{}` has no host route", contrib.key),
                ));
            }
        }

        if let Some(expected) = &self.package_checksum {
            let package = self.synthetic_package()?;
            if &package.checksum != expected {
                return Err(HarnessError::failed(
                    "checksum_mismatch",
                    format!("expected {expected}, got {}", package.checksum),
                ));
            }
        }

        Ok(())
    }

    fn synthetic_package(&self) -> HarnessResult<ExtensionPackage> {
        let artifact = serde_json::json!({
            "manifest": self.manifest,
            "resources": self.resources,
        });
        let checksum = {
            let bytes = serde_json::to_vec(&artifact).unwrap_or_default();
            let mut hash: u64 = 0xcbf29ce484222325;
            for b in bytes {
                hash ^= u64::from(b);
                hash = hash.wrapping_mul(0x100000001b3);
            }
            format!("{hash:016x}")
        };
        Ok(ExtensionPackage {
            manifest: self.manifest.clone(),
            checksum,
            artifact,
            files: vec!["synthetic".into()],
        })
    }
}

fn map_preflight(err: PreflightError) -> HarnessError {
    let code = match &err {
        PreflightError::IncompatibleApiVersion { .. } => "incompatible_api",
        PreflightError::UndeclaredCapability { .. } => "missing_capability",
        PreflightError::DuplicateContribution { kind, .. } if kind == "resource" => {
            "duplicate_resource"
        }
        PreflightError::DuplicateContribution { .. } => "duplicate_contribution",
        PreflightError::InvalidManifest { .. } => "manifest_invalid",
        _ => "preflight",
    };
    HarnessError::failed(code, err.to_string())
}

/// Convenience builder for a minimal valid menu-capable extension.
pub fn sample_manifest(id: &str) -> ExtensionManifest {
    let mut m = ExtensionManifest::compiled(id, "0.1.0");
    m.capabilities = vec!["menu".into()];
    m.contributions = vec![ContributionDescriptor::owned(
        id,
        ContributionKind::Menu,
        "sample.menu",
    )];
    m.display_name_i18n
        .insert("en".into(), "Sample".into());
    m
}

/// Helper to force an incompatible API range (minimum major 2).
pub fn incompatible_api_range() -> ApiVersionRange {
    ApiVersionRange {
        minimum: PlatformVersion::new(2, 0, 0),
        maximum_exclusive: None,
    }
}
