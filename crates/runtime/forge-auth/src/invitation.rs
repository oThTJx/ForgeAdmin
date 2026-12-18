//! Invitation tokens bound to one intended identity/email.
//! Only a keyed hash of the token is stored.

use crate::error::AuthError;
use crate::session::unix_now;
use hmac::{Hmac, Mac};
use rand_core::{OsRng, RngCore};
use sha2::Sha256;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use thiserror::Error;
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvitationToken {
    pub id: String,
    pub email: String,
    pub user_id: Option<String>,
    pub expires_at: Option<u64>,
    pub accepted_at: Option<u64>,
    pub revoked: bool,
}

#[derive(Debug, Clone)]
pub struct IssuedInvitation {
    /// Full plaintext token — show once.
    pub plaintext: String,
    pub token: InvitationToken,
}

#[derive(Debug, Clone)]
pub struct InvitationRecord {
    pub token: InvitationToken,
    pub token_hash: String,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum InvitationError {
    #[error("invalid invitation token")]
    InvalidToken,
    #[error("invitation expired")]
    Expired,
    #[error("invitation revoked")]
    Revoked,
    #[error("invitation already used")]
    AlreadyUsed,
    #[error("invitation identity mismatch")]
    IdentityMismatch,
    #[error("invitation not found")]
    NotFound,
    #[error("{0}")]
    Message(String),
}

impl From<InvitationError> for AuthError {
    fn from(value: InvitationError) -> Self {
        match value {
            InvitationError::InvalidToken | InvitationError::NotFound => {
                AuthError::InvalidCredentials
            }
            InvitationError::Expired | InvitationError::AlreadyUsed | InvitationError::Revoked => {
                AuthError::Unauthorized("invitation inactive")
            }
            InvitationError::IdentityMismatch => AuthError::Forbidden("invitation.identity"),
            InvitationError::Message(m) => AuthError::Message(m),
        }
    }
}

#[derive(Clone)]
pub struct InvitationService {
    pepper: Arc<Vec<u8>>,
    by_id: Arc<Mutex<HashMap<String, InvitationRecord>>>,
}

impl InvitationService {
    pub fn new(pepper: impl AsRef<[u8]>) -> Self {
        let pepper = pepper.as_ref().to_vec();
        assert!(
            !pepper.is_empty(),
            "InvitationService requires a non-empty pepper"
        );
        Self {
            pepper: Arc::new(pepper),
            by_id: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn issue(
        &self,
        email: impl Into<String>,
        user_id: Option<String>,
        expires_at: Option<u64>,
    ) -> Result<IssuedInvitation, InvitationError> {
        let email = normalize_email(email.into());
        if email.is_empty() || !email.contains('@') {
            return Err(InvitationError::Message("invalid email".into()));
        }
        let id = Uuid::new_v4().to_string();
        let secret = random_hex(24);
        let plaintext = format!("inv_{id}_{secret}");
        let token_hash = keyed_hash(&self.pepper, &plaintext)?;
        let token = InvitationToken {
            id: id.clone(),
            email,
            user_id,
            expires_at,
            accepted_at: None,
            revoked: false,
        };
        let record = InvitationRecord {
            token: token.clone(),
            token_hash,
        };
        self.by_id.lock().expect("poison").insert(id, record);
        Ok(IssuedInvitation { plaintext, token })
    }

    /// Redeem a plaintext token without an email round-trip: the token already
    /// carries its bound email. Verifies hash, revocation, single use and TTL.
    pub fn redeem(&self, plaintext: &str) -> Result<InvitationToken, InvitationError> {
        let id = parse_invitation_id(plaintext).ok_or(InvitationError::InvalidToken)?;
        let expected = keyed_hash(&self.pepper, plaintext)?;
        let mut by_id = self.by_id.lock().expect("poison");
        let record = by_id.get_mut(&id).ok_or(InvitationError::InvalidToken)?;
        if !constant_time_eq(&record.token_hash, &expected) {
            return Err(InvitationError::InvalidToken);
        }
        if record.token.revoked {
            return Err(InvitationError::Revoked);
        }
        if record.token.accepted_at.is_some() {
            return Err(InvitationError::AlreadyUsed);
        }
        if record.token.expires_at.is_some_and(|exp| unix_now() >= exp) {
            return Err(InvitationError::Expired);
        }
        record.token.accepted_at = Some(unix_now());
        Ok(record.token.clone())
    }

    pub fn accept(
        &self,
        plaintext: &str,
        email: impl AsRef<str>,
    ) -> Result<InvitationToken, InvitationError> {
        let email = normalize_email(email.as_ref().to_string());
        let id = parse_invitation_id(plaintext).ok_or(InvitationError::InvalidToken)?;
        let expected = keyed_hash(&self.pepper, plaintext)?;

        let mut by_id = self.by_id.lock().expect("poison");
        let record = by_id.get_mut(&id).ok_or(InvitationError::InvalidToken)?;
        if !constant_time_eq(&record.token_hash, &expected) {
            return Err(InvitationError::InvalidToken);
        }
        if record.token.revoked {
            return Err(InvitationError::Revoked);
        }
        if record.token.accepted_at.is_some() {
            return Err(InvitationError::AlreadyUsed);
        }
        if record.token.expires_at.is_some_and(|exp| unix_now() >= exp) {
            return Err(InvitationError::Expired);
        }
        if record.token.email != email {
            return Err(InvitationError::IdentityMismatch);
        }
        record.token.accepted_at = Some(unix_now());
        Ok(record.token.clone())
    }

    pub fn revoke(&self, id: &str) -> Result<(), InvitationError> {
        let mut by_id = self.by_id.lock().expect("poison");
        let record = by_id.get_mut(id).ok_or(InvitationError::NotFound)?;
        record.token.revoked = true;
        Ok(())
    }

    pub fn inspect(&self, id: &str) -> Option<InvitationRecord> {
        self.by_id.lock().expect("poison").get(id).cloned()
    }
}

fn parse_invitation_id(plaintext: &str) -> Option<String> {
    let mut parts = plaintext.splitn(3, '_');
    let kind = parts.next()?;
    let id = parts.next()?;
    let secret = parts.next()?;
    if kind != "inv" || id.is_empty() || secret.is_empty() {
        return None;
    }
    Some(id.to_string())
}

fn normalize_email(email: String) -> String {
    email.trim().to_lowercase()
}

fn keyed_hash(pepper: &[u8], value: &str) -> Result<String, InvitationError> {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(pepper)
        .map_err(|e| InvitationError::Message(e.to_string()))?;
    mac.update(value.as_bytes());
    Ok(hex_encode(&mac.finalize().into_bytes()))
}

fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    OsRng.fill_bytes(&mut buf);
    hex_encode(&buf)
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.bytes().zip(b.bytes()) {
        diff |= x ^ y;
    }
    diff == 0
}
