//! Pre-side-effect plugin catalog validation.

use crate::contribution::{ContributionDescriptor, ContributionKind};
use crate::manifest::{PluginId, PluginManifest};
use forge_contracts::PlatformVersion;
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum PreflightError {
    #[error("duplicate plugin id: {0}")]
    DuplicatePluginId(String),
    #[error("incompatible api version for plugin {plugin}: platform {platform}")]
    IncompatibleApiVersion { plugin: String, platform: String },
    #[error("missing required dependency {dependency} for plugin {plugin}")]
    MissingDependency { plugin: String, dependency: String },
    #[error("plugin dependency cycle involving {0}")]
    DependencyCycle(String),
    #[error("duplicate contribution {kind}:{key} ({first} vs {second})")]
    DuplicateContribution {
        kind: String,
        key: String,
        first: String,
        second: String,
    },
    #[error("plugin {plugin} contributed {kind} without declaring capability")]
    UndeclaredCapability { plugin: String, kind: String },
    #[error("contribution mismatch for plugin {plugin}: {detail}")]
    ContributionMismatch { plugin: String, detail: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PreflightReport {
    pub warnings: Vec<String>,
    pub validated_plugins: Vec<String>,
}

#[derive(Debug)]
struct RegisteredPlugin {
    manifest: PluginManifest,
    contributions: Vec<ContributionDescriptor>,
}

#[derive(Debug)]
pub struct PluginPreflight {
    platform_version: PlatformVersion,
    plugins: BTreeMap<String, RegisteredPlugin>,
}

impl PluginPreflight {
    pub fn new(platform_version: PlatformVersion) -> Self {
        Self {
            platform_version,
            plugins: BTreeMap::new(),
        }
    }

    pub fn register(
        &mut self,
        manifest: PluginManifest,
        contributions: Vec<ContributionDescriptor>,
    ) -> Result<(), PreflightError> {
        let id = manifest.id.as_str().to_string();
        if self.plugins.contains_key(&id) {
            return Err(PreflightError::DuplicatePluginId(id));
        }

        if !manifest.api_version.accepts(&self.platform_version) {
            return Err(PreflightError::IncompatibleApiVersion {
                plugin: id,
                platform: self.platform_version.to_string(),
            });
        }

        // When capabilities are declared, every contribution kind must be listed.
        // An empty capability list remains unrestricted (used by conflict-only tests).
        let caps: BTreeSet<&str> = manifest.capabilities.iter().map(String::as_str).collect();
        if !caps.is_empty() {
            for contrib in &contributions {
                let kind = contrib.kind;
                let declared = caps.iter().any(|c| {
                    ContributionKind::from_capability(c) == Some(kind) || *c == kind.as_str()
                });
                if !declared {
                    return Err(PreflightError::UndeclaredCapability {
                        plugin: id,
                        kind: kind.as_str().to_string(),
                    });
                }
            }
        }

        let contributions = contributions
            .into_iter()
            .map(|mut c| {
                c.owner = PluginId::new(&id).expect("registered id valid");
                c
            })
            .collect();

        self.plugins.insert(
            id,
            RegisteredPlugin {
                manifest,
                contributions,
            },
        );
        Ok(())
    }

    pub fn validate(&self) -> Result<PreflightReport, PreflightError> {
        self.validate_dependencies()?;
        self.validate_contribution_uniqueness()?;

        let mut validated_plugins: Vec<String> = self.plugins.keys().cloned().collect();
        validated_plugins.sort();
        Ok(PreflightReport {
            warnings: Vec::new(),
            validated_plugins,
        })
    }

    fn validate_dependencies(&self) -> Result<(), PreflightError> {
        for (id, plugin) in &self.plugins {
            for dep in &plugin.manifest.dependencies {
                let dep_id = dep.id.as_str();
                if !self.plugins.contains_key(dep_id) {
                    return Err(PreflightError::MissingDependency {
                        plugin: id.clone(),
                        dependency: dep_id.to_string(),
                    });
                }
            }
        }

        // Cycle detection via DFS color marks.
        let mut visiting = BTreeSet::new();
        let mut visited = BTreeSet::new();
        for id in self.plugins.keys() {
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
        if let Some(plugin) = self.plugins.get(id) {
            for dep in &plugin.manifest.dependencies {
                self.dfs_deps(dep.id.as_str(), visiting, visited)?;
            }
        }
        visiting.remove(id);
        visited.insert(id.to_string());
        Ok(())
    }

    fn validate_contribution_uniqueness(&self) -> Result<(), PreflightError> {
        let mut seen: BTreeMap<String, String> = BTreeMap::new();
        for (plugin_id, plugin) in &self.plugins {
            for contrib in &plugin.contributions {
                let key = contrib.conflict_key();
                if let Some(first) = seen.get(&key) {
                    return Err(PreflightError::DuplicateContribution {
                        kind: contrib.kind.as_str().to_string(),
                        key: contrib.key.clone(),
                        first: first.clone(),
                        second: plugin_id.clone(),
                    });
                }
                seen.insert(key, plugin_id.clone());
            }
        }
        Ok(())
    }
}
