//! Inline JSON Schema documents carried by Capability descriptors.

use serde::{Deserialize, Serialize};

use crate::canonical::canonical_json_sha256;

use super::error::{CapabilityError, CapabilityErrorCode, CapabilityResult};

/// Schema identity + version + checksum + embedded document.
///
/// Development cutover: a schema reference without an inline document is
/// rejected. There is no external-registry resolution path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SchemaRef {
    pub id: String,
    pub version: semver::Version,
    pub checksum: String,
    pub document: serde_json::Value,
}

impl SchemaRef {
    /// Build a schema ref from an inline JSON Schema document.
    ///
    /// Checksum is SHA-256 over RFC 8785 JCS bytes of `document`.
    pub fn inline(
        id: impl Into<String>,
        version: &str,
        document: serde_json::Value,
    ) -> CapabilityResult<Self> {
        let id = id.into();
        if id.trim().is_empty() {
            return Err(CapabilityError::new(
                CapabilityErrorCode::SchemaInvalid,
                "schema ref id must not be empty",
            ));
        }
        let version = semver::Version::parse(version).map_err(|e| {
            CapabilityError::new(
                CapabilityErrorCode::VersionIncompatible,
                format!("invalid schema version: {e}"),
            )
        })?;
        let checksum = canonical_json_sha256(&document);
        Ok(Self {
            id,
            version,
            checksum,
            document,
        })
    }

    pub fn validate(&self) -> CapabilityResult<()> {
        if self.id.trim().is_empty() {
            return Err(CapabilityError::new(
                CapabilityErrorCode::SchemaInvalid,
                "schema ref id must not be empty",
            ));
        }
        if self.checksum.trim().is_empty() {
            return Err(CapabilityError::new(
                CapabilityErrorCode::SchemaInvalid,
                "schema ref checksum is required",
            ));
        }
        let expected = canonical_json_sha256(&self.document);
        if self.checksum != expected {
            return Err(CapabilityError::new(
                CapabilityErrorCode::SchemaInvalid,
                format!(
                    "schema ref checksum drift for `{}` (expected {expected}, got {})",
                    self.id, self.checksum
                ),
            ));
        }
        Ok(())
    }
}
