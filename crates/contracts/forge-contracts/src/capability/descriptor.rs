//! CapabilityDescriptor DTO, builder, and format gate.

use serde::{Deserialize, Serialize};

use super::error::{CapabilityError, CapabilityErrorCode, CapabilityResult};
use super::policy::CapabilityPolicy;

/// Current major format for CapabilityDescriptor JSON.
pub const CAPABILITY_DESCRIPTOR_FORMAT: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub enum CapabilityKind {
    Command,
    Query,
    Event,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub enum EffectClass {
    ReadOnly,
    Mutating,
    Destructive,
    External,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub enum IdempotencyClass {
    NotApplicable,
    Supported,
    Required,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub enum AuditClass {
    NotApplicable,
    BestEffort,
    Required,
}

/// Schema identity + version + checksum (required when schema is present).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchemaRef {
    pub id: String,
    pub version: semver::Version,
    pub checksum: String,
}

impl SchemaRef {
    pub fn parse(
        id: impl Into<String>,
        version: &str,
        checksum: impl Into<String>,
    ) -> CapabilityResult<Self> {
        let version = semver::Version::parse(version).map_err(|e| {
            CapabilityError::new(
                CapabilityErrorCode::VersionIncompatible,
                format!("invalid schema version: {e}"),
            )
        })?;
        Ok(Self {
            id: id.into(),
            version,
            checksum: checksum.into(),
        })
    }
}

/// Invokable Capability contract metadata (Contribution-carried; ADR-022).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityDescriptor {
    pub format_version: u32,
    pub id: String,
    pub version: semver::Version,
    pub kind: CapabilityKind,
    pub input: Option<SchemaRef>,
    pub output: Option<SchemaRef>,
    pub policy: CapabilityPolicy,
    pub effect: EffectClass,
    pub idempotency: IdempotencyClass,
    pub audit: AuditClass,
    pub trace: bool,
}

impl CapabilityDescriptor {
    pub fn builder(id: impl Into<String>) -> CapabilityDescriptorBuilder {
        CapabilityDescriptorBuilder {
            id: id.into(),
            version: None,
            kind: None,
            input: None,
            output: None,
            policy: None,
            effect: None,
            idempotency: None,
            audit: None,
            trace: None,
        }
    }

    pub fn to_json(&self) -> CapabilityResult<Vec<u8>> {
        serde_json::to_vec(self).map_err(|e| {
            CapabilityError::new(
                CapabilityErrorCode::SchemaInvalid,
                format!("capability descriptor serialize failed: {e}"),
            )
        })
    }

    pub fn from_json(bytes: &[u8]) -> CapabilityResult<Self> {
        let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| {
            CapabilityError::new(
                CapabilityErrorCode::SchemaInvalid,
                format!("capability descriptor deserialize failed: {e}"),
            )
        })?;
        let format_version = value
            .get("format_version")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| {
                CapabilityError::new(
                    CapabilityErrorCode::SchemaInvalid,
                    "missing format_version",
                )
            })?;
        if format_version != u64::from(CAPABILITY_DESCRIPTOR_FORMAT) {
            return Err(CapabilityError::new(
                CapabilityErrorCode::SchemaVersionUnsupported,
                format!(
                    "unsupported capability descriptor format_version {format_version} (supported major {})",
                    CAPABILITY_DESCRIPTOR_FORMAT
                ),
            ));
        }
        serde_json::from_value(value).map_err(|e| {
            CapabilityError::new(
                CapabilityErrorCode::SchemaInvalid,
                format!("capability descriptor decode failed: {e}"),
            )
        })
    }
}

#[derive(Debug, Clone)]
pub struct CapabilityDescriptorBuilder {
    id: String,
    version: Option<String>,
    kind: Option<CapabilityKind>,
    input: Option<SchemaRef>,
    output: Option<SchemaRef>,
    policy: Option<CapabilityPolicy>,
    effect: Option<EffectClass>,
    idempotency: Option<IdempotencyClass>,
    audit: Option<AuditClass>,
    trace: Option<bool>,
}

impl CapabilityDescriptorBuilder {
    pub fn version(mut self, version: impl Into<String>) -> Self {
        self.version = Some(version.into());
        self
    }

    pub fn kind(mut self, kind: CapabilityKind) -> Self {
        self.kind = Some(kind);
        self
    }

    pub fn input(mut self, input: SchemaRef) -> Self {
        self.input = Some(input);
        self
    }

    pub fn output(mut self, output: SchemaRef) -> Self {
        self.output = Some(output);
        self
    }

    pub fn policy(mut self, policy: CapabilityPolicy) -> Self {
        self.policy = Some(policy);
        self
    }

    pub fn effect(mut self, effect: EffectClass) -> Self {
        self.effect = Some(effect);
        self
    }

    pub fn idempotency(mut self, idempotency: IdempotencyClass) -> Self {
        self.idempotency = Some(idempotency);
        self
    }

    pub fn audit(mut self, audit: AuditClass) -> Self {
        self.audit = Some(audit);
        self
    }

    pub fn trace(mut self, trace: bool) -> Self {
        self.trace = Some(trace);
        self
    }

    pub fn build(self) -> CapabilityResult<CapabilityDescriptor> {
        if self.id.trim().is_empty() {
            return Err(CapabilityError::new(
                CapabilityErrorCode::SchemaInvalid,
                "capability id must not be empty",
            ));
        }

        let version_raw = self.version.ok_or_else(|| {
            CapabilityError::new(
                CapabilityErrorCode::SchemaInvalid,
                "capability version is required",
            )
        })?;
        let version = semver::Version::parse(&version_raw).map_err(|e| {
            CapabilityError::new(
                CapabilityErrorCode::VersionIncompatible,
                format!("invalid capability version `{version_raw}`: {e}"),
            )
        })?;

        let kind = self.kind.ok_or_else(|| {
            CapabilityError::new(
                CapabilityErrorCode::SchemaInvalid,
                "capability kind is required",
            )
        })?;
        let policy = self.policy.ok_or_else(|| {
            CapabilityError::new(
                CapabilityErrorCode::SchemaInvalid,
                "capability policy is required",
            )
        })?;
        let effect = self.effect.ok_or_else(|| {
            CapabilityError::new(
                CapabilityErrorCode::SchemaInvalid,
                "capability effect is required",
            )
        })?;
        let idempotency = self.idempotency.ok_or_else(|| {
            CapabilityError::new(
                CapabilityErrorCode::SchemaInvalid,
                "capability idempotency is required",
            )
        })?;
        let audit = self.audit.ok_or_else(|| {
            CapabilityError::new(
                CapabilityErrorCode::SchemaInvalid,
                "capability audit is required",
            )
        })?;
        let trace = self.trace.unwrap_or(false);

        validate_policy(&policy)?;
        validate_schema_ref(self.input.as_ref())?;
        validate_schema_ref(self.output.as_ref())?;
        validate_effect_contract(effect, idempotency, audit)?;

        Ok(CapabilityDescriptor {
            format_version: CAPABILITY_DESCRIPTOR_FORMAT,
            id: self.id,
            version,
            kind,
            input: self.input,
            output: self.output,
            policy,
            effect,
            idempotency,
            audit,
            trace,
        })
    }
}

fn validate_policy(policy: &CapabilityPolicy) -> CapabilityResult<()> {
    if policy.policy.trim().is_empty() {
        return Err(CapabilityError::new(
            CapabilityErrorCode::SchemaInvalid,
            "capability policy name must not be empty",
        ));
    }
    reject_duplicates("permission", &policy.permissions)?;
    reject_duplicates("scope", &policy.scopes)?;
    reject_duplicates("obligation", &policy.obligations)?;
    Ok(())
}

fn reject_duplicates(label: &str, values: &[String]) -> CapabilityResult<()> {
    let mut seen = std::collections::BTreeSet::new();
    for value in values {
        if !seen.insert(value.as_str()) {
            return Err(CapabilityError::new(
                CapabilityErrorCode::SchemaInvalid,
                format!("duplicate policy {label} demand: {value}"),
            ));
        }
    }
    Ok(())
}

fn validate_schema_ref(schema: Option<&SchemaRef>) -> CapabilityResult<()> {
    let Some(schema) = schema else {
        return Ok(());
    };
    if schema.id.trim().is_empty() {
        return Err(CapabilityError::new(
            CapabilityErrorCode::SchemaInvalid,
            "schema ref id must not be empty",
        ));
    }
    if schema.checksum.trim().is_empty() {
        return Err(CapabilityError::new(
            CapabilityErrorCode::SchemaInvalid,
            "schema ref checksum is required for non-None SchemaRef",
        ));
    }
    Ok(())
}

fn validate_effect_contract(
    effect: EffectClass,
    idempotency: IdempotencyClass,
    audit: AuditClass,
) -> CapabilityResult<()> {
    if effect == EffectClass::Destructive && idempotency != IdempotencyClass::Required {
        return Err(CapabilityError::new(
            CapabilityErrorCode::EffectContractInvalid,
            "destructive capabilities require IdempotencyClass::Required",
        ));
    }
    if matches!(effect, EffectClass::Mutating | EffectClass::Destructive | EffectClass::External)
        && audit == AuditClass::NotApplicable
    {
        return Err(CapabilityError::new(
            CapabilityErrorCode::EffectContractInvalid,
            "mutating/destructive/external capabilities must declare an audit class",
        ));
    }
    Ok(())
}
