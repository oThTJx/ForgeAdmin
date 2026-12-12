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

/// Baseline password policy for product surfaces (create / change / reset).
///
/// 8–128 characters with at least one ASCII letter and one digit. This is the
/// floor every admin surface must enforce; apps may layer stricter checks.
const COMMON_WEAK_PASSWORDS: &[&str] = &[
    "admin",
    "admin123",
    "change-me-please",
    "change-me-please1",
    "password",
    "password1",
    "12345678",
    "forgeharness-test-only-9f3a!",
];

pub fn validate_password(raw: &str) -> Result<(), String> {
    if COMMON_WEAK_PASSWORDS
        .iter()
        .any(|weak| raw.eq_ignore_ascii_case(weak))
    {
        return Err("password is a known weak default".into());
    }
    let len = raw.chars().count();
    if len < 8 {
        return Err("password must be at least 8 characters".into());
    }
    if len > 128 {
        return Err("password must be at most 128 characters".into());
    }
    if !raw.chars().any(|c| c.is_ascii_alphabetic()) || !raw.chars().any(|c| c.is_ascii_digit()) {
        return Err("password must contain both letters and digits".into());
    }
    Ok(())
}

#[cfg(test)]
mod policy_tests {
    use super::validate_password;

    #[test]
    fn enforces_floor() {
        assert!(validate_password("abcd1234").is_ok());
        assert!(validate_password("admin123").is_err());
        assert!(validate_password("short1").is_err());
        assert!(validate_password("onlyletters").is_err());
        assert!(validate_password("12345678").is_err());
        assert!(validate_password(&"a1".repeat(200)).is_err());
    }
}
