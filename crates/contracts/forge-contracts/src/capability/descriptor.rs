//! CapabilityDescriptor DTO, builder, and format gate.

use serde::{Deserialize, Serialize};

use super::error::{CapabilityError, CapabilityErrorCode, CapabilityResult};
use super::policy::CapabilityPolicy;
use super::schema::SchemaRef;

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

/// Invokable Capability contract metadata (Contribution-carried; ADR-022).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CapabilityDescriptor {
    pub format_version: u32,
    pub id: String,
    pub version: semver::Version,
    pub description: String,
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
            description: None,
            kind: None,
            input: None,
            output: None,
            schema_error: None,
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
                CapabilityError::new(CapabilityErrorCode::SchemaInvalid, "missing format_version")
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
        let desc: Self = serde_json::from_value(value).map_err(|e| {
            CapabilityError::new(
                CapabilityErrorCode::SchemaInvalid,
                format!("capability descriptor decode failed: {e}"),
            )
        })?;
        desc.validate()?;
        Ok(desc)
    }

    pub fn validate(&self) -> CapabilityResult<()> {
        if self.id.trim().is_empty() {
            return Err(CapabilityError::new(
                CapabilityErrorCode::SchemaInvalid,
                "capability id must not be empty",
            ));
        }
        if self.description.trim().is_empty() {
            return Err(CapabilityError::new(
                CapabilityErrorCode::SchemaInvalid,
                "capability description must not be empty",
            ));
        }
        validate_policy(&self.policy)?;
        if let Some(input) = &self.input {
            input.validate()?;
        }
        if let Some(output) = &self.output {
            output.validate()?;
        }
        validate_effect_contract(self.effect, self.idempotency, self.audit)?;
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct CapabilityDescriptorBuilder {
    id: String,
    version: Option<String>,
    description: Option<String>,
    kind: Option<CapabilityKind>,
    input: Option<SchemaRef>,
    output: Option<SchemaRef>,
    schema_error: Option<CapabilityError>,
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

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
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

    pub fn input_schema(
        mut self,
        id: impl Into<String>,
        version: &str,
        document: serde_json::Value,
    ) -> Self {
        match SchemaRef::inline(id, version, document) {
            Ok(schema) => self.input = Some(schema),
            Err(err) => self.schema_error = Some(err),
        }
        self
    }

    pub fn output_schema(
        mut self,
        id: impl Into<String>,
        version: &str,
        document: serde_json::Value,
    ) -> Self {
        match SchemaRef::inline(id, version, document) {
            Ok(schema) => self.output = Some(schema),
            Err(err) => self.schema_error = Some(err),
        }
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
        if let Some(err) = self.schema_error {
            return Err(err);
        }
        if self.id.trim().is_empty() {
            return Err(CapabilityError::new(
                CapabilityErrorCode::SchemaInvalid,
                "capability id must not be empty",
            ));
        }

        let description = self.description.ok_or_else(|| {
            CapabilityError::new(
                CapabilityErrorCode::SchemaInvalid,
                "capability description is required",
            )
        })?;
        if description.trim().is_empty() {
            return Err(CapabilityError::new(
                CapabilityErrorCode::SchemaInvalid,
                "capability description must not be empty",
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

        if let Some(input) = &self.input {
            input.validate()?;
        }
        if let Some(output) = &self.output {
            output.validate()?;
        }
        validate_policy(&policy)?;
        validate_effect_contract(effect, idempotency, audit)?;

        Ok(CapabilityDescriptor {
            format_version: CAPABILITY_DESCRIPTOR_FORMAT,
            id: self.id,
            version,
            description,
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
    if matches!(
        effect,
        EffectClass::Mutating | EffectClass::Destructive | EffectClass::External
    ) && audit == AuditClass::NotApplicable
    {
        return Err(CapabilityError::new(
            CapabilityErrorCode::EffectContractInvalid,
            "mutating/destructive/external capabilities must declare an audit class",
        ));
    }
    Ok(())
}
