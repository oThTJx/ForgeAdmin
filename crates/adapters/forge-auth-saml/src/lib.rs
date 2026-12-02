//! Optional SAML assertion adapter.
//!
//! Assertions are never trusted until an IdP signature verifies. This crate
//! validates issuer, audience, expiry, and assertion-ID replay without pulling
//! a C xmlsec toolchain; hosts can wrap full metadata/HTTP-POST separately.

use forge_kernel::core::{AttrMap, Identity};
use rsa::pkcs1v15::{Signature, VerifyingKey};
use rsa::signature::{SignatureEncoding, Signer, Verifier};
use rsa::RsaPublicKey;
use sha2::Sha256;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SamlError {
    #[error("unsigned saml assertion")]
    Unsigned,
    #[error("invalid saml signature")]
    InvalidSignature,
    #[error("invalid saml issuer")]
    InvalidIssuer,
    #[error("invalid saml audience")]
    InvalidAudience,
    #[error("saml assertion expired")]
    Expired,
    #[error("saml assertion replay")]
    Replay,
    #[error("malformed saml assertion")]
    Malformed,
    #[error("{0}")]
    Message(String),
}

/// Configured IdP trust anchor for assertion validation.
#[derive(Debug, Clone)]
pub struct SamlIdentityProvider {
    pub entity_id: String,
    pub audience: String,
    pub verifying_key: RsaPublicKey,
}

/// Validated SAML subject mapped into Forge identity primitives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SamlClaims {
    pub assertion_id: String,
    pub subject: String,
    pub identity: Identity,
}

/// Replay-aware assertion validator.
#[derive(Clone)]
pub struct SamlAssertionValidator {
    idp: SamlIdentityProvider,
    seen_ids: Arc<Mutex<HashSet<String>>>,
    now_unix: Arc<dyn Fn() -> u64 + Send + Sync>,
}

impl SamlAssertionValidator {
    pub fn new(idp: SamlIdentityProvider) -> Self {
        Self {
            idp,
            seen_ids: Arc::new(Mutex::new(HashSet::new())),
            now_unix: Arc::new(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0)
            }),
        }
    }

    pub fn with_clock<F>(mut self, clock: F) -> Self
    where
        F: Fn() -> u64 + Send + Sync + 'static,
    {
        self.now_unix = Arc::new(clock);
        self
    }

    pub fn idp(&self) -> &SamlIdentityProvider {
        &self.idp
    }

    /// Validate a compact assertion document and its RSA-SHA256 signature.
    ///
    /// `signature` must be a PKCS#1 v1.5 RSA signature over the raw
    /// `assertion_xml` bytes. Empty signatures are rejected before any claim
    /// is treated as trusted.
    pub fn validate(&self, assertion_xml: &str, signature: &[u8]) -> Result<SamlClaims, SamlError> {
        if signature.is_empty() {
            return Err(SamlError::Unsigned);
        }

        let verifying = VerifyingKey::<Sha256>::new(self.idp.verifying_key.clone());
        let sig = Signature::try_from(signature).map_err(|_| SamlError::InvalidSignature)?;
        verifying
            .verify(assertion_xml.as_bytes(), &sig)
            .map_err(|_| SamlError::InvalidSignature)?;

        let parsed = parse_assertion(assertion_xml)?;
        if parsed.issuer != self.idp.entity_id {
            return Err(SamlError::InvalidIssuer);
        }
        if parsed.audience != self.idp.audience {
            return Err(SamlError::InvalidAudience);
        }
        let now = (self.now_unix)();
        if now >= parsed.not_on_or_after {
            return Err(SamlError::Expired);
        }

        {
            let mut seen = self.seen_ids.lock().expect("poison");
            if !seen.insert(parsed.id.clone()) {
                return Err(SamlError::Replay);
            }
        }

        let mut attrs = AttrMap::new();
        attrs.insert("saml.issuer", parsed.issuer.clone());
        Ok(SamlClaims {
            assertion_id: parsed.id,
            subject: parsed.subject.clone(),
            identity: Identity {
                user_id: Some(parsed.subject),
                entry: None,
                attrs,
                perm_version: 0,
            },
        })
    }
}

#[derive(Debug, Clone)]
struct ParsedAssertion {
    id: String,
    issuer: String,
    audience: String,
    not_on_or_after: u64,
    subject: String,
}

/// Minimal assertion document used by this adapter and its tests:
///
/// ```xml
/// <Assertion ID="..." Issuer="..." Audience="..." NotOnOrAfter="1700000600" Subject="alice"/>
/// ```
pub fn format_assertion(
    id: &str,
    issuer: &str,
    audience: &str,
    not_on_or_after: u64,
    subject: &str,
) -> String {
    format!(
        "<Assertion ID=\"{id}\" Issuer=\"{issuer}\" Audience=\"{audience}\" NotOnOrAfter=\"{not_on_or_after}\" Subject=\"{subject}\"/>"
    )
}

fn parse_assertion(xml: &str) -> Result<ParsedAssertion, SamlError> {
    let xml = xml.trim();
    if !xml.starts_with("<Assertion ") || !xml.ends_with("/>") {
        return Err(SamlError::Malformed);
    }
    Ok(ParsedAssertion {
        id: attr(xml, "ID")?,
        issuer: attr(xml, "Issuer")?,
        audience: attr(xml, "Audience")?,
        not_on_or_after: attr(xml, "NotOnOrAfter")?
            .parse()
            .map_err(|_| SamlError::Malformed)?,
        subject: attr(xml, "Subject")?,
    })
}

fn attr(xml: &str, name: &str) -> Result<String, SamlError> {
    let key = format!("{name}=\"");
    let start = xml.find(&key).ok_or(SamlError::Malformed)? + key.len();
    let end = xml[start..].find('"').ok_or(SamlError::Malformed)? + start;
    let value = &xml[start..end];
    if value.is_empty() {
        return Err(SamlError::Malformed);
    }
    Ok(value.to_string())
}

/// Test helper: sign assertion bytes with an RSA private key.
pub fn sign_assertion_rsa(
    signing_key: &rsa::pkcs1v15::SigningKey<Sha256>,
    assertion_xml: &str,
) -> Result<Vec<u8>, SamlError> {
    let sig = signing_key.sign(assertion_xml.as_bytes());
    Ok(sig.to_bytes().to_vec())
}
