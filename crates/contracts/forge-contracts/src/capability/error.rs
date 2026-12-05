//! Stable Capability contract diagnostic codes.

/// Frozen Capability error codes (machine-stable identifiers).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapabilityErrorCode {
    Unknown,
    Duplicate,
    OwnerConflict,
    VersionIncompatible,
    BindingMissing,
    PolicyUnknown,
    SchemaInvalid,
    SchemaVersionUnsupported,
    EffectContractInvalid,
}

impl CapabilityErrorCode {
    pub fn as_code(&self) -> &'static str {
        match self {
            Self::Unknown => "CAPABILITY_UNKNOWN",
            Self::Duplicate => "CAPABILITY_DUPLICATE",
            Self::OwnerConflict => "CAPABILITY_OWNER_CONFLICT",
            Self::VersionIncompatible => "CAPABILITY_VERSION_INCOMPATIBLE",
            Self::BindingMissing => "CAPABILITY_BINDING_MISSING",
            Self::PolicyUnknown => "CAPABILITY_POLICY_UNKNOWN",
            Self::SchemaInvalid => "CAPABILITY_SCHEMA_INVALID",
            Self::SchemaVersionUnsupported => "CAPABILITY_SCHEMA_VERSION_UNSUPPORTED",
            Self::EffectContractInvalid => "CAPABILITY_EFFECT_CONTRACT_INVALID",
        }
    }
}

/// Capability contract error with a stable code and human message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityError {
    pub code: CapabilityErrorCode,
    pub message: String,
}

impl CapabilityError {
    pub fn new(code: CapabilityErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for CapabilityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code.as_code(), self.message)
    }
}

impl std::error::Error for CapabilityError {}

pub type CapabilityResult<T> = Result<T, CapabilityError>;
