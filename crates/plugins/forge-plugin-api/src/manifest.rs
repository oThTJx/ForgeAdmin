//! Versioned plugin manifest (`forge.plugin/v1`).

use forge_contracts::PlatformVersion;
use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use thiserror::Error;

pub const PLUGIN_MANIFEST_SCHEMA_VERSION: &str = "forge.plugin/v1";

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ManifestError {
    #[error("invalid plugin id: {0}")]
    InvalidPluginId(String),
    #[error("invalid plugin version: {0}")]
    InvalidPluginVersion(String),
    #[error("empty api version range")]
    EmptyApiVersionRange,
    #[error("native plugin must not declare an endpoint")]
    NativeMustNotHaveEndpoint,
    #[error("remote plugin requires an endpoint")]
    RemoteRequiresEndpoint,
}

/// Reverse-DNS plugin identifier (`forge.plugin.orders`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct PluginId(String);

impl PluginId {
    pub fn new(raw: &str) -> Result<Self, ManifestError> {
        validate_plugin_id(raw)?;
        Ok(Self(raw.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PluginId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for PluginId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        PluginId::new(&raw).map_err(de::Error::custom)
    }
}

fn validate_plugin_id(raw: &str) -> Result<(), ManifestError> {
    let parts: Vec<&str> = raw.split('.').collect();
    if parts.len() < 3 {
        return Err(ManifestError::InvalidPluginId(raw.to_string()));
    }
    for part in parts {
        if part.is_empty()
            || !part
                .chars()
                .all(|c| matches!(c, 'a'..='z' | '0'..='9' | '-'))
        {
            return Err(ManifestError::InvalidPluginId(raw.to_string()));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginKind {
    Native,
    Remote,
}

/// Inclusive minimum / exclusive maximum platform API range.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiVersionRange {
    pub minimum: PlatformVersion,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maximum_exclusive: Option<PlatformVersion>,
}

impl ApiVersionRange {
    pub fn major_1() -> Self {
        Self {
            minimum: PlatformVersion::new(1, 0, 0),
            maximum_exclusive: Some(PlatformVersion::new(2, 0, 0)),
        }
    }

    pub fn accepts(&self, version: &PlatformVersion) -> bool {
        if version < &self.minimum {
            return false;
        }
        match self.maximum_exclusive {
            Some(max) => version < &max,
            None => true,
        }
    }

    pub fn validate(&self) -> Result<(), ManifestError> {
        if let Some(max) = self.maximum_exclusive {
            if max <= self.minimum {
                return Err(ManifestError::EmptyApiVersionRange);
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginDependency {
    pub id: PluginId,
    /// Semver requirement string (e.g. `^0.1`).
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PluginManifest {
    pub schema_version: String,
    pub id: PluginId,
    pub version: String,
    pub api_version: ApiVersionRange,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub display_name_i18n: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub description_i18n: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    pub kind: PluginKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dependencies: Vec<PluginDependency>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub optional_dependencies: Vec<PluginDependency>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capabilities: Vec<String>,
}

impl PluginManifest {
    pub fn native(id: &str, version: &str) -> Self {
        let id = PluginId::new(id).expect("valid plugin id");
        let version = semver::Version::parse(version)
            .map(|v| v.to_string())
            .unwrap_or_else(|_| panic!("valid semver: {version}"));
        Self {
            schema_version: PLUGIN_MANIFEST_SCHEMA_VERSION.to_string(),
            id,
            version,
            api_version: ApiVersionRange::major_1(),
            display_name_i18n: BTreeMap::new(),
            description_i18n: BTreeMap::new(),
            license: None,
            kind: PluginKind::Native,
            endpoint: None,
            dependencies: Vec::new(),
            optional_dependencies: Vec::new(),
            capabilities: Vec::new(),
        }
    }

    pub fn validate(&self) -> Result<(), ManifestError> {
        validate_plugin_id(self.id.as_str())?;
        if semver::Version::parse(&self.version).is_err() {
            return Err(ManifestError::InvalidPluginVersion(self.version.clone()));
        }
        self.api_version.validate()?;
        match self.kind {
            PluginKind::Native if self.endpoint.is_some() => {
                Err(ManifestError::NativeMustNotHaveEndpoint)
            }
            PluginKind::Remote
                if self
                    .endpoint
                    .as_ref()
                    .map(|s| s.trim().is_empty())
                    .unwrap_or(true) =>
            {
                Err(ManifestError::RemoteRequiresEndpoint)
            }
            _ => Ok(()),
        }
    }
}

impl<'de> Deserialize<'de> for PluginManifest {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Raw {
            schema_version: String,
            id: PluginId,
            version: String,
            api_version: ApiVersionRange,
            #[serde(default)]
            display_name_i18n: BTreeMap<String, String>,
            #[serde(default)]
            description_i18n: BTreeMap<String, String>,
            #[serde(default)]
            license: Option<String>,
            kind: PluginKind,
            #[serde(default)]
            endpoint: Option<String>,
            #[serde(default)]
            dependencies: Vec<PluginDependency>,
            #[serde(default)]
            optional_dependencies: Vec<PluginDependency>,
            #[serde(default)]
            capabilities: Vec<String>,
        }

        let raw = Raw::deserialize(deserializer)?;
        let manifest = PluginManifest {
            schema_version: raw.schema_version,
            id: raw.id,
            version: raw.version,
            api_version: raw.api_version,
            display_name_i18n: raw.display_name_i18n,
            description_i18n: raw.description_i18n,
            license: raw.license,
            kind: raw.kind,
            endpoint: raw.endpoint,
            dependencies: raw.dependencies,
            optional_dependencies: raw.optional_dependencies,
            capabilities: raw.capabilities,
        };
        manifest.validate().map_err(de::Error::custom)?;
        Ok(manifest)
    }
}
