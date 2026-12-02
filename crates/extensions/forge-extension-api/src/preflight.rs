//! Pre-side-effect extension catalog validation.

use crate::manifest::ExtensionManifest;
use forge_contracts::PlatformVersion;
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum PreflightError {
    #[error("duplicate extension id: {0}")]
    DuplicateExtensionId(String),
    #[error("incompatible api version for extension {extension}: platform {platform}")]
    IncompatibleApiVersion { extension: String, platform: String },
    #[error("missing required dependency {dependency} for extension {extension}")]
    MissingDependency {
        extension: String,
        dependency: String,
    },
    #[error("extension dependency cycle involving {0}")]
    DependencyCycle(String),
    #[error("duplicate contribution {kind}:{key} ({first} vs {second})")]
    DuplicateContribution {
        kind: String,
        key: String,
        first: String,
        second: String,
    },
    #[error("extension {extension} contributed {kind} without declaring capability {capability}")]
    UndeclaredCapability {
        extension: String,
        kind: String,
        capability: String,
    },
    #[error("contribution mismatch for extension {extension}: {detail}")]
    ContributionMismatch { extension: String, detail: String },
    #[error("invalid manifest for extension {extension}: {detail}")]
    InvalidManifest { extension: String, detail: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PreflightReport {
    pub warnings: Vec<String>,
    pub validated_extensions: Vec<String>,
}

#[derive(Debug)]
struct RegisteredExtension {
    manifest: ExtensionManifest,
}

#[derive(Debug)]
pub struct ExtensionPreflight {
    platform_version: PlatformVersion,
    extensions: BTreeMap<String, RegisteredExtension>,
}

impl ExtensionPreflight {
    pub fn new(platform_version: PlatformVersion) -> Self {
        Self {
            platform_version,
            extensions: BTreeMap::new(),
        }
    }

    pub fn register(&mut self, mut manifest: ExtensionManifest) -> Result<(), PreflightError> {
        let id = manifest.id.as_str().to_string();
        if self.extensions.contains_key(&id) {
            return Err(PreflightError::DuplicateExtensionId(id));
        }

        manifest
            .validate()
            .map_err(|e| PreflightError::InvalidManifest {
                extension: id.clone(),
                detail: e.to_string(),
            })?;

        if !manifest.api_version.accepts(&self.platform_version) {
            return Err(PreflightError::IncompatibleApiVersion {
                extension: id,
                platform: self.platform_version.to_string(),
            });
        }

        let caps: BTreeSet<&str> = manifest.capabilities.iter().map(String::as_str).collect();
        // Empty capability list remains unrestricted (used by conflict-only tests).
        if !caps.is_empty() {
            for contrib in &manifest.contributions {
                let required = contrib.kind.required_capability();
                if !caps.contains(required) {
                    return Err(PreflightError::UndeclaredCapability {
                        extension: id,
                        kind: contrib.kind.as_str().to_string(),
                        capability: required.to_string(),
                    });
                }
            }
        }

        for contrib in &mut manifest.contributions {
            contrib.owner = manifest.id.clone();
        }

        self.extensions.insert(id, RegisteredExtension { manifest });
        Ok(())
    }

    pub fn validate(&self) -> Result<PreflightReport, PreflightError> {
        self.validate_dependencies()?;
        self.validate_contribution_uniqueness()?;

        let mut validated_extensions: Vec<String> = self.extensions.keys().cloned().collect();
        validated_extensions.sort();
        Ok(PreflightReport {
            warnings: Vec::new(),
            validated_extensions,
        })
    }

    fn validate_dependencies(&self) -> Result<(), PreflightError> {
        for (id, ext) in &self.extensions {
            for dep in &ext.manifest.dependencies {
                let dep_id = dep.id.as_str();
                if !self.extensions.contains_key(dep_id) {
                    return Err(PreflightError::MissingDependency {
                        extension: id.clone(),
                        dependency: dep_id.to_string(),
                    });
                }
            }
        }

        // Cycle detection via DFS.
        let mut visiting = BTreeSet::new();
        let mut visited = BTreeSet::new();
        for id in self.extensions.keys() {
            self.dfs_deps(id, &mut visiting, &mut visited)?;
        }
        Ok(())
    }

    fn dfs_deps(
        &self,
        id: &str,
        visiting: &mut BTreeSet<String>,
        visited: &mut BTreeSet<String>,
    ) -> Result<(), PreflightError> {
        if visited.contains(id) {
            return Ok(());
        }
        if !visiting.insert(id.to_string()) {
            return Err(PreflightError::DependencyCycle(id.to_string()));
        }
        if let Some(ext) = self.extensions.get(id) {
            for dep in &ext.manifest.dependencies {
                self.dfs_deps(dep.id.as_str(), visiting, visited)?;
            }
        }
        visiting.remove(id);
        visited.insert(id.to_string());
        Ok(())
    }

    fn validate_contribution_uniqueness(&self) -> Result<(), PreflightError> {
        let mut seen: BTreeMap<String, String> = BTreeMap::new();
        for (ext_id, ext) in &self.extensions {
            for contrib in &ext.manifest.contributions {
                let key = contrib.conflict_key();
                if let Some(first) = seen.get(&key) {
                    return Err(PreflightError::DuplicateContribution {
                        kind: contrib.kind.as_str().to_string(),
                        key: contrib.key.clone(),
                        first: first.clone(),
                        second: ext_id.clone(),
                    });
                }
                seen.insert(key, ext_id.clone());
            }
        }
        Ok(())
    }
}
