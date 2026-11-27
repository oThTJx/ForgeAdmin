//! Pluggable password hashing (ADR-016).
//!
//! Product default is Argon2id via [`default_hasher`].
//! Use [`PlaintextPasswordHasher`] / [`plaintext_hasher`] **only** in unit tests.

use crate::error::{AuthError, AuthResult};
use argon2::password_hash::{PasswordHash, PasswordHasher as _, PasswordVerifier, SaltString};
use argon2::Argon2;
use rand_core::OsRng;
use std::sync::Arc;

pub trait PasswordHasher: Send + Sync {
    fn hash(&self, raw: &str) -> AuthResult<String>;
    fn verify(&self, raw: &str, encoded: &str) -> AuthResult<bool>;
}

/// Test-only helper: stores and compares plaintext. Never use in production.
#[derive(Debug, Default, Clone, Copy)]
pub struct PlaintextPasswordHasher;

impl PasswordHasher for PlaintextPasswordHasher {
    fn hash(&self, raw: &str) -> AuthResult<String> {
        Ok(raw.to_string())
    }

    fn verify(&self, raw: &str, encoded: &str) -> AuthResult<bool> {
        Ok(raw == encoded)
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Argon2PasswordHasher;

impl PasswordHasher for Argon2PasswordHasher {
    fn hash(&self, raw: &str) -> AuthResult<String> {
        let salt = SaltString::generate(&mut OsRng);
        let hash = Argon2::default()
            .hash_password(raw.as_bytes(), &salt)
            .map_err(|e| AuthError::Message(e.to_string()))?
            .to_string();
        Ok(hash)
    }

    fn verify(&self, raw: &str, encoded: &str) -> AuthResult<bool> {
        let parsed = PasswordHash::new(encoded).map_err(|e| AuthError::Message(e.to_string()))?;
        Ok(Argon2::default()
            .verify_password(raw.as_bytes(), &parsed)
            .is_ok())
    }
}

/// Product default: Argon2id.
pub fn default_hasher() -> Arc<dyn PasswordHasher> {
    Arc::new(Argon2PasswordHasher)
}

pub fn argon2_hasher() -> Arc<dyn PasswordHasher> {
    Arc::new(Argon2PasswordHasher)
}

/// Explicit plaintext hasher for ephemeral tests only.
pub fn plaintext_hasher() -> Arc<dyn PasswordHasher> {
    Arc::new(PlaintextPasswordHasher)
}
