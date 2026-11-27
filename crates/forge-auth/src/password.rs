//! Pluggable password hashing (ADR-016).
//!
//! With feature `argon2` (default), [`default_hasher`] is Argon2id.
//! Use [`PlaintextPasswordHasher`] only for ephemeral demos / migration.

use crate::error::AuthResult;
use std::sync::Arc;

pub trait PasswordHasher: Send + Sync {
    fn hash(&self, raw: &str) -> AuthResult<String>;
    fn verify(&self, raw: &str, encoded: &str) -> AuthResult<bool>;
}

/// Demo / migration helper: stores and compares plaintext.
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

#[cfg(feature = "argon2")]
#[derive(Debug, Default, Clone, Copy)]
pub struct Argon2PasswordHasher;

#[cfg(feature = "argon2")]
impl PasswordHasher for Argon2PasswordHasher {
    fn hash(&self, raw: &str) -> AuthResult<String> {
        use crate::error::AuthError;
        use argon2::password_hash::{PasswordHasher as _, SaltString};
        use argon2::Argon2;
        use rand_core::OsRng;

        let salt = SaltString::generate(&mut OsRng);
        let hash = Argon2::default()
            .hash_password(raw.as_bytes(), &salt)
            .map_err(|e| AuthError::Message(e.to_string()))?
            .to_string();
        Ok(hash)
    }

    fn verify(&self, raw: &str, encoded: &str) -> AuthResult<bool> {
        use crate::error::AuthError;
        use argon2::password_hash::{PasswordHash, PasswordVerifier};
        use argon2::Argon2;

        let parsed = PasswordHash::new(encoded).map_err(|e| AuthError::Message(e.to_string()))?;
        Ok(Argon2::default()
            .verify_password(raw.as_bytes(), &parsed)
            .is_ok())
    }
}

/// Product default: Argon2id when `argon2` feature is on; otherwise plaintext.
pub fn default_hasher() -> Arc<dyn PasswordHasher> {
    #[cfg(feature = "argon2")]
    {
        Arc::new(Argon2PasswordHasher)
    }
    #[cfg(not(feature = "argon2"))]
    {
        Arc::new(PlaintextPasswordHasher)
    }
}

#[cfg(feature = "argon2")]
pub fn argon2_hasher() -> Arc<dyn PasswordHasher> {
    Arc::new(Argon2PasswordHasher)
}

pub fn plaintext_hasher() -> Arc<dyn PasswordHasher> {
    Arc::new(PlaintextPasswordHasher)
}
