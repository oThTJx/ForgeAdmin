//! Opaque secret values that refuse to leak through Debug/Display/Serialize.

use serde::{Serialize, Serializer};
use std::fmt;

/// Secret payload that redacts itself in logs and JSON.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretString(String);

impl SecretString {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Explicit reveal for trusted call sites (DB connect, crypto, etc.).
    pub fn reveal(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretString([redacted])")
    }
}

impl fmt::Display for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

impl Serialize for SecretString {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str("[REDACTED]")
    }
}

/// Resolve secret material for dotted config paths (`database.password`).
pub trait SecretProvider: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<SecretString>, crate::ConfigError>;
}

/// Empty provider used when no secret backend is configured.
#[derive(Debug, Default, Clone, Copy)]
pub struct NullSecretProvider;

impl SecretProvider for NullSecretProvider {
    fn get(&self, _key: &str) -> Result<Option<SecretString>, crate::ConfigError> {
        Ok(None)
    }
}
