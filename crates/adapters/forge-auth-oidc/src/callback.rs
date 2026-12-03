use crate::authorize::{OidcProviderConfig, PendingAuthorization};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use forge_kernel::core::{AttrMap, EntryId, Identity};
use jsonwebtoken::{decode, Algorithm, DecodingKey, Validation};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub type OidcResult<T> = Result<T, OidcError>;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum OidcError {
    #[error("invalid oauth state")]
    InvalidState,
    #[error("invalid nonce")]
    InvalidNonce,
    #[error("invalid issuer")]
    InvalidIssuer,
    #[error("invalid audience")]
    InvalidAudience,
    #[error("token expired")]
    Expired,
    #[error("invalid pkce verifier")]
    InvalidPkceVerifier,
    #[error("invalid token signature")]
    InvalidSignature,
    #[error("missing id_token")]
    MissingIdToken,
    #[error("{0}")]
    Message(String),
}

/// Request posted to the token endpoint (or a test double).
#[derive(Debug, Clone)]
pub struct TokenExchangeRequest {
    pub token_endpoint: String,
    pub code: String,
    pub redirect_uri: String,
    pub client_id: String,
    pub client_secret: Option<String>,
    pub code_verifier: String,
}

/// Minimal token endpoint response we care about.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenResponse {
    pub id_token: Option<String>,
    pub access_token: Option<String>,
    pub token_type: Option<String>,
    pub expires_in: Option<u64>,
}

/// Pluggable token endpoint (HTTP client or local IdP in tests).
pub trait TokenClient: Send + Sync {
    fn exchange(&self, req: &TokenExchangeRequest) -> OidcResult<TokenResponse>;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IdTokenClaims {
    pub iss: String,
    pub sub: String,
    pub aud: Audience,
    pub exp: u64,
    pub iat: u64,
    pub nonce: String,
    #[serde(default)]
    pub email: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum Audience {
    One(String),
    Many(Vec<String>),
}

impl Audience {
    pub fn contains(&self, expected: &str) -> bool {
        match self {
            Audience::One(a) => a == expected,
            Audience::Many(list) => list.iter().any(|a| a == expected),
        }
    }
}

/// Validated OIDC identity mapped into Forge primitives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OidcClaims {
    pub subject: String,
    pub email: Option<String>,
    pub identity: Identity,
}

pub(crate) fn validate_token_response(
    config: &OidcProviderConfig,
    decoding_key: &DecodingKey,
    pending: &PendingAuthorization,
    tokens: &TokenResponse,
    now_unix: u64,
) -> OidcResult<OidcClaims> {
    let id_token = tokens
        .id_token
        .as_deref()
        .ok_or(OidcError::MissingIdToken)?;

    let mut validation = Validation::new(Algorithm::HS256);
    validation.validate_exp = false; // we apply `now_unix` ourselves for testability
    validation.validate_aud = false;
    validation.set_issuer(std::slice::from_ref(&config.issuer));
    validation.required_spec_claims.clear();
    validation.required_spec_claims.insert("iss".into());
    validation.required_spec_claims.insert("sub".into());
    validation.required_spec_claims.insert("aud".into());
    validation.required_spec_claims.insert("exp".into());
    validation.required_spec_claims.insert("nonce".into());

    let data = decode::<IdTokenClaims>(id_token, decoding_key, &validation).map_err(|e| {
        use jsonwebtoken::errors::ErrorKind;
        match e.kind() {
            ErrorKind::InvalidSignature | ErrorKind::InvalidToken => OidcError::InvalidSignature,
            ErrorKind::InvalidIssuer => OidcError::InvalidIssuer,
            _ => OidcError::Message(e.to_string()),
        }
    })?;

    let claims = data.claims;
    if claims.iss != config.issuer {
        return Err(OidcError::InvalidIssuer);
    }
    if !claims.aud.contains(&config.audience) {
        return Err(OidcError::InvalidAudience);
    }
    if claims.nonce != pending.nonce {
        return Err(OidcError::InvalidNonce);
    }
    if now_unix >= claims.exp {
        return Err(OidcError::Expired);
    }

    let mut attrs = AttrMap::new();
    if let Some(email) = &claims.email {
        attrs.insert("email", email.clone());
    }

    Ok(OidcClaims {
        subject: claims.sub.clone(),
        email: claims.email.clone(),
        identity: Identity {
            user_id: Some(claims.sub),
            entry: config.default_entry.clone().map(EntryId),
            attrs,
            perm_version: 0,
        },
    })
}

pub(crate) fn base64url_nopad(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Verify a presented PKCE verifier against an S256 challenge.
pub fn verify_pkce_s256(verifier: &str, challenge: &str) -> OidcResult<()> {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(verifier.as_bytes());
    let computed = base64url_nopad(&digest);
    if constant_time_eq(&computed, challenge) {
        Ok(())
    } else {
        Err(OidcError::InvalidPkceVerifier)
    }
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
