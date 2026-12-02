//! Scoped capability tokens for remote extensions.

use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::collections::BTreeSet;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use thiserror::Error;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CapabilityError {
    #[error("capability token expired")]
    Expired,
    #[error("capability `{0}` not granted")]
    NotGranted(String),
    #[error("invalid capability token signature")]
    BadSignature,
    #[error("malformed capability token")]
    Malformed,
    #[error("replayed nonce")]
    Replay,
    #[error("request expired")]
    RequestExpired,
    #[error("unsigned remote extensions require allow_unsigned")]
    UnsignedForbidden,
}

/// Auth mode negotiated during handshake.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthMode {
    SignedToken,
    Mtls,
    /// Development-only; host must set `allow_unsigned`.
    UnsignedDev,
}

impl AuthMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SignedToken => "signed_token",
            Self::Mtls => "mtls",
            Self::UnsignedDev => "unsigned_dev",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "signed_token" => Some(Self::SignedToken),
            "mtls" => Some(Self::Mtls),
            "unsigned_dev" => Some(Self::UnsignedDev),
            _ => None,
        }
    }
}

/// Signed, scoped capability grant carried on every remote operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityToken {
    pub extension_id: String,
    pub session_id: String,
    pub capabilities: BTreeSet<String>,
    pub issued_unix_ms: i64,
    pub expires_unix_ms: i64,
    pub nonce: String,
    /// Hex HMAC-SHA256 over the canonical payload (excluding `signature`).
    pub signature: String,
}

impl CapabilityToken {
    pub fn issue(
        signing_key: &[u8],
        extension_id: impl Into<String>,
        session_id: impl Into<String>,
        capabilities: impl IntoIterator<Item = impl Into<String>>,
        ttl: Duration,
        nonce: impl Into<String>,
    ) -> Self {
        let now = now_unix_ms();
        let mut token = Self {
            extension_id: extension_id.into(),
            session_id: session_id.into(),
            capabilities: capabilities.into_iter().map(Into::into).collect(),
            issued_unix_ms: now,
            expires_unix_ms: now + ttl.as_millis() as i64,
            nonce: nonce.into(),
            signature: String::new(),
        };
        token.signature = sign(signing_key, &token);
        token
    }

    pub fn verify(&self, signing_key: &[u8], now_ms: i64) -> Result<(), CapabilityError> {
        if now_ms > self.expires_unix_ms {
            return Err(CapabilityError::Expired);
        }
        let expected = sign(signing_key, self);
        if !constant_time_eq(&expected, &self.signature) {
            return Err(CapabilityError::BadSignature);
        }
        Ok(())
    }

    pub fn require(&self, capability: &str) -> Result<(), CapabilityError> {
        if self.capabilities.contains(capability) {
            Ok(())
        } else {
            Err(CapabilityError::NotGranted(capability.to_string()))
        }
    }

    pub fn encode(&self) -> String {
        let json = serde_json::to_vec(self).expect("capability token json");
        base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, json)
    }

    pub fn decode(raw: &str) -> Result<Self, CapabilityError> {
        let bytes = base64::Engine::decode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, raw)
            .map_err(|_| CapabilityError::Malformed)?;
        serde_json::from_slice(&bytes).map_err(|_| CapabilityError::Malformed)
    }
}

fn sign(key: &[u8], token: &CapabilityToken) -> String {
    let mut mac = HmacSha256::new_from_slice(key).expect("hmac key");
    mac.update(token.extension_id.as_bytes());
    mac.update(b"|");
    mac.update(token.session_id.as_bytes());
    mac.update(b"|");
    for cap in &token.capabilities {
        mac.update(cap.as_bytes());
        mac.update(b",");
    }
    mac.update(b"|");
    mac.update(token.issued_unix_ms.to_string().as_bytes());
    mac.update(b"|");
    mac.update(token.expires_unix_ms.to_string().as_bytes());
    mac.update(b"|");
    mac.update(token.nonce.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.bytes()
        .zip(b.bytes())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}

pub fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_signed_token() {
        let token = CapabilityToken::issue(
            b"secret",
            "forge.extension.demo",
            "sess-1",
            ["resource.query"],
            Duration::from_secs(60),
            "n1",
        );
        token.verify(b"secret", now_unix_ms()).expect("ok");
        assert!(token.require("resource.query").is_ok());
        assert!(token.require("admin.write").is_err());
        let encoded = token.encode();
        let decoded = CapabilityToken::decode(&encoded).expect("decode");
        assert_eq!(decoded, token);
    }
}
