//! Versioned extension manifest (`forge.extension/v1`).

use crate::contribution::ContributionDescriptor;
use forge_contracts::PlatformVersion;
use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::time::Duration;
use thiserror::Error;

pub const EXTENSION_MANIFEST_SCHEMA_VERSION: &str = "forge.extension/v1";

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ManifestError {
    #[error("invalid extension id: {0}")]
    InvalidExtensionId(String),
    #[error("invalid extension version: {0}")]
    InvalidExtensionVersion(String),
    #[error("empty api version range")]
    EmptyApiVersionRange,
    #[error("compiled extension must not declare an endpoint")]
    CompiledMustNotHaveEndpoint,
    #[error("remote extension requires an endpoint")]
    RemoteRequiresEndpoint,
    #[error("invalid schema version: {0}")]
    InvalidSchemaVersion(String),
    #[error("invalid license: {0}")]
    InvalidLicense(String),
    #[error("invalid i18n map entry")]
    InvalidI18n,
    #[error("duplicate capability: {0}")]
    DuplicateCapability(String),
    #[error("empty capability name")]
    EmptyCapability,
    #[error("invalid health check: {0}")]
    InvalidHealthCheck(String),
    #[error("invalid dependency requirement: {0}")]
    InvalidDependencyRequirement(String),
}

/// Reverse-DNS extension identifier (`forge.extension.orders`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct ExtensionId(String);

impl ExtensionId {
    pub fn new(raw: &str) -> Result<Self, ManifestError> {
        validate_extension_id(raw)?;
        Ok(Self(raw.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ExtensionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for ExtensionId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        ExtensionId::new(&raw).map_err(de::Error::custom)
    }
}

fn validate_extension_id(raw: &str) -> Result<(), ManifestError> {
    let parts: Vec<&str> = raw.split('.').collect();
    if parts.len() < 3 {
        return Err(ManifestError::InvalidExtensionId(raw.to_string()));
    }
    for part in parts {
        if part.is_empty()
            || !part
                .chars()
                .all(|c| matches!(c, 'a'..='z' | '0'..='9' | '-'))
        {
            return Err(ManifestError::InvalidExtensionId(raw.to_string()));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtensionKind {
    Compiled,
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
pub struct ExtensionDependency {
    pub id: ExtensionId,
    /// Semver requirement (e.g. `^0.1`).
    #[serde(alias = "version")]
    pub requirement: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthCheckDefinition {
    pub id: String,
    #[serde(with = "humantime_serde_duration")]
    pub timeout: Duration,
}

mod humantime_serde_duration {
    use serde::{Deserialize, Deserializer, Serializer};
    use std::time::Duration;

    pub fn serialize<S>(value: &Duration, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_u64(value.as_millis() as u64)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Duration, D::Error>
    where
        D: Deserializer<'de>,
    {
        let ms = u64::deserialize(deserializer)?;
        Ok(Duration::from_millis(ms))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExtensionManifest {
    pub schema_version: String,
    pub id: ExtensionId,
    pub version: String,
    pub api_version: ApiVersionRange,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub display_name_i18n: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub description_i18n: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    pub kind: ExtensionKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dependencies: Vec<ExtensionDependency>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub optional_dependencies: Vec<ExtensionDependency>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capabilities: Vec<String>,
    /// JSON Schema object describing configuration; defaults live in schema, not ambient values.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_schema: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub health_checks: Vec<HealthCheckDefinition>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contributions: Vec<ContributionDescriptor>,
}

impl ExtensionManifest {
    pub fn compiled(id: &str, version: &str) -> Self {
        let id = ExtensionId::new(id).expect("valid extension id");
        let version = semver::Version::parse(version)
            .unwrap_or_else(|_| panic!("valid semver: {version}"))
            .to_string();
        Self {
            schema_version: EXTENSION_MANIFEST_SCHEMA_VERSION.into(),
            id,
            version,
            api_version: ApiVersionRange::major_1(),
            display_name_i18n: BTreeMap::new(),
            description_i18n: BTreeMap::new(),
            license: Some("MIT".into()),
            kind: ExtensionKind::Compiled,
            endpoint: None,
            dependencies: Vec::new(),
            optional_dependencies: Vec::new(),
            capabilities: Vec::new(),
            config_schema: None,
            health_checks: Vec::new(),
            contributions: Vec::new(),
        }
    }

    pub fn validate(&self) -> Result<(), ManifestError> {
        if self.schema_version != EXTENSION_MANIFEST_SCHEMA_VERSION {
            return Err(ManifestError::InvalidSchemaVersion(
                self.schema_version.clone(),
            ));
        }
        semver::Version::parse(&self.version)
            .map_err(|e| ManifestError::InvalidExtensionVersion(e.to_string()))?;
        self.api_version.validate()?;
        validate_i18n(&self.display_name_i18n)?;
        validate_i18n(&self.description_i18n)?;
        if let Some(license) = &self.license {
            validate_spdx(license)?;
        }
        match self.kind {
            ExtensionKind::Compiled if self.endpoint.is_some() => {
                return Err(ManifestError::CompiledMustNotHaveEndpoint);
            }
            ExtensionKind::Remote
                if self
                    .endpoint
                    .as_ref()
                    .map(|s| s.trim().is_empty())
                    .unwrap_or(true) =>
            {
                return Err(ManifestError::RemoteRequiresEndpoint);
            }
            _ => {}
        }
        let mut seen = BTreeSet::new();
        for cap in &self.capabilities {
            if cap.trim().is_empty() {
                return Err(ManifestError::EmptyCapability);
            }
            if !seen.insert(cap.clone()) {
                return Err(ManifestError::DuplicateCapability(cap.clone()));
            }
        }
        for dep in self
            .dependencies
            .iter()
            .chain(self.optional_dependencies.iter())
        {
            semver::VersionReq::parse(&dep.requirement)
                .map_err(|e| ManifestError::InvalidDependencyRequirement(e.to_string()))?;
        }
        for hc in &self.health_checks {
            if hc.id.trim().is_empty() {
                return Err(ManifestError::InvalidHealthCheck(
                    "empty health check id".into(),
                ));
            }
            if hc.timeout.is_zero() || hc.timeout > Duration::from_secs(300) {
                return Err(ManifestError::InvalidHealthCheck(format!(
                    "timeout out of bounds for {}",
                    hc.id
                )));
            }
        }
        Ok(())
    }
}

fn validate_i18n(map: &BTreeMap<String, String>) -> Result<(), ManifestError> {
    for (k, v) in map {
        if k.trim().is_empty() || v.trim().is_empty() {
            return Err(ManifestError::InvalidI18n);
        }
    }
    Ok(())
}

fn validate_spdx(license: &str) -> Result<(), ManifestError> {
    // Lightweight SPDX-ish check: non-empty token with allowed punctuation.
    if license.trim().is_empty()
        || !license
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '+' | '(' | ')' | ' '))
    {
        return Err(ManifestError::InvalidLicense(license.into()));
    }
    Ok(())
}

impl<'de> Deserialize<'de> for ExtensionManifest {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Raw {
            schema_version: String,
            id: ExtensionId,
            version: String,
            api_version: ApiVersionRange,
            #[serde(default)]
            display_name_i18n: BTreeMap<String, String>,
            #[serde(default)]
            description_i18n: BTreeMap<String, String>,
            #[serde(default)]
            license: Option<String>,
            kind: ExtensionKind,
            #[serde(default)]
            endpoint: Option<String>,
            #[serde(default)]
            dependencies: Vec<ExtensionDependency>,
            #[serde(default)]
            optional_dependencies: Vec<ExtensionDependency>,
            #[serde(default)]
            capabilities: Vec<String>,
            #[serde(default)]
            config_schema: Option<serde_json::Value>,
            #[serde(default)]
            health_checks: Vec<HealthCheckDefinition>,
            #[serde(default)]
            contributions: Vec<ContributionDescriptor>,
        }

        let raw = Raw::deserialize(deserializer)?;
        let manifest = ExtensionManifest {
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
            config_schema: raw.config_schema,
            health_checks: raw.health_checks,
            contributions: raw.contributions,
        };
        manifest.validate().map_err(de::Error::custom)?;
        Ok(manifest)
    }
}
