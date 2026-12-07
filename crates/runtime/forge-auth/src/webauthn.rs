//! WebAuthn (passkey) relying-party subset: origin-bound single-use challenges,
//! public-credential storage, monotonic sign counters, and revocation.
//!
//! Assertion crypto uses ES256 (P-256 + SHA-256). A soft
//! [`WebAuthnTestAuthenticator`] is included for deterministic tests.

use crate::error::AuthError;
use crate::session::unix_now;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use p256::ecdsa::{signature::Signer, signature::Verifier, Signature, SigningKey, VerifyingKey};
use p256::elliptic_curve::rand_core::OsRng as P256OsRng;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use thiserror::Error;
use uuid::Uuid;

const CHALLENGE_TTL_SECS: u64 = 300;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum WebAuthnError {
    #[error("unknown challenge")]
    UnknownChallenge,
    #[error("challenge already used")]
    ChallengeReuse,
    #[error("challenge expired")]
    ChallengeExpired,
    #[error("origin mismatch")]
    OriginMismatch,
    #[error("rp id mismatch")]
    RpIdMismatch,
    #[error("invalid signature")]
    InvalidSignature,
    #[error("counter regression")]
    CounterRegression,
    #[error("credential revoked")]
    Revoked,
    #[error("credential not found")]
    NotFound,
    #[error("credential not allowed")]
    NotAllowed,
    #[error("{0}")]
    Message(String),
}

impl From<WebAuthnError> for AuthError {
    fn from(value: WebAuthnError) -> Self {
        match value {
            WebAuthnError::Revoked | WebAuthnError::NotAllowed => AuthError::Forbidden("webauthn"),
            WebAuthnError::Message(m) => AuthError::Message(m),
            other => AuthError::Unauthorized(match other {
                WebAuthnError::UnknownChallenge => "webauthn challenge",
                WebAuthnError::ChallengeReuse => "webauthn challenge reuse",
                WebAuthnError::ChallengeExpired => "webauthn challenge expired",
                WebAuthnError::OriginMismatch => "webauthn origin",
                WebAuthnError::RpIdMismatch => "webauthn rp id",
                WebAuthnError::InvalidSignature => "webauthn signature",
                WebAuthnError::CounterRegression => "webauthn counter",
                WebAuthnError::NotFound => "webauthn credential",
                _ => "webauthn",
            }),
        }
    }
}

/// Stored public credential material only (no private key).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebAuthnCredential {
    pub id: String,
    pub user_id: String,
    pub public_key: Vec<u8>,
    pub sign_count: u32,
    pub origin: String,
    pub revoked: bool,
}

/// Registration ceremony options issued by the RP.
#[derive(Debug, Clone)]
pub struct WebAuthnRegistration {
    pub challenge_id: String,
    pub challenge: Vec<u8>,
    pub rp_id: String,
    pub origin: String,
    pub user_id: String,
    pub created_at_unix: u64,
}

/// Assertion ceremony options issued by the RP.
#[derive(Debug, Clone)]
pub struct WebAuthnAssertionRequest {
    pub challenge_id: String,
    pub challenge: Vec<u8>,
    pub rp_id: String,
    pub origin: String,
    pub user_id: String,
    pub allow_credential_ids: Vec<String>,
    pub created_at_unix: u64,
}

/// Alias matching the plan name.
pub type WebAuthnAssertion = WebAuthnAssertionRequest;

/// Client payload for completing a registration ceremony.
#[derive(Debug, Clone)]
pub struct RegistrationFinish<'a> {
    pub client_origin: &'a str,
    pub credential_id: String,
    pub public_key: Vec<u8>,
    pub sign_count: u32,
    pub client_data_json: &'a [u8],
    pub authenticator_data: &'a [u8],
    pub signature: &'a [u8],
}

/// Client payload for completing an assertion ceremony.
#[derive(Debug, Clone)]
pub struct AssertionFinish<'a> {
    pub client_origin: &'a str,
    pub credential_id: &'a str,
    pub sign_count: u32,
    pub client_data_json: &'a [u8],
    pub authenticator_data: &'a [u8],
    pub signature: &'a [u8],
}

#[derive(Debug, Clone)]
struct PendingChallenge {
    challenge: Vec<u8>,
    origin: String,
    rp_id: String,
    user_id: String,
    kind: ChallengeKind,
    used: bool,
    created_at_unix: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChallengeKind {
    Registration,
    Assertion,
}

#[derive(Clone)]
pub struct WebAuthnService {
    rp_id: String,
    origin: String,
    challenges: Arc<Mutex<HashMap<String, PendingChallenge>>>,
    credentials: Arc<Mutex<HashMap<String, WebAuthnCredential>>>,
    by_user: Arc<Mutex<HashMap<String, Vec<String>>>>,
}

impl WebAuthnService {
    pub fn new(rp_id: impl Into<String>, origin: impl Into<String>) -> Self {
        Self {
            rp_id: rp_id.into(),
            origin: origin.into(),
            challenges: Arc::new(Mutex::new(HashMap::new())),
            credentials: Arc::new(Mutex::new(HashMap::new())),
            by_user: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn rp_id(&self) -> &str {
        &self.rp_id
    }

    pub fn origin(&self) -> &str {
        &self.origin
    }

    pub fn begin_registration(
        &self,
        user_id: impl Into<String>,
    ) -> Result<WebAuthnRegistration, WebAuthnError> {
        let user_id = user_id.into();
        let challenge_id = Uuid::new_v4().to_string();
        let challenge = random_bytes(32);
        let created_at_unix = unix_now();
        let pending = PendingChallenge {
            challenge: challenge.clone(),
            origin: self.origin.clone(),
            rp_id: self.rp_id.clone(),
            user_id: user_id.clone(),
            kind: ChallengeKind::Registration,
            used: false,
            created_at_unix,
        };
        self.challenges
            .lock()
            .expect("poison")
            .insert(challenge_id.clone(), pending);
        Ok(WebAuthnRegistration {
            challenge_id,
            challenge,
            rp_id: self.rp_id.clone(),
            origin: self.origin.clone(),
            user_id,
            created_at_unix,
        })
    }

    pub fn begin_assertion(
        &self,
        user_id: impl Into<String>,
    ) -> Result<WebAuthnAssertionRequest, WebAuthnError> {
        let user_id = user_id.into();
        let allow = {
            let by_user = self.by_user.lock().expect("poison");
            by_user.get(&user_id).cloned().unwrap_or_default()
        };
        if allow.is_empty() {
            return Err(WebAuthnError::NotFound);
        }

        let challenge_id = Uuid::new_v4().to_string();
        let challenge = random_bytes(32);
        let created_at_unix = unix_now();
        self.challenges.lock().expect("poison").insert(
            challenge_id.clone(),
            PendingChallenge {
                challenge: challenge.clone(),
                origin: self.origin.clone(),
                rp_id: self.rp_id.clone(),
                user_id: user_id.clone(),
                kind: ChallengeKind::Assertion,
                used: false,
                created_at_unix,
            },
        );
        Ok(WebAuthnAssertionRequest {
            challenge_id,
            challenge,
            rp_id: self.rp_id.clone(),
            origin: self.origin.clone(),
            user_id,
            allow_credential_ids: allow,
            created_at_unix,
        })
    }

    pub fn finish_registration(
        &self,
        registration: &WebAuthnRegistration,
        finish: RegistrationFinish<'_>,
    ) -> Result<WebAuthnCredential, WebAuthnError> {
        self.consume_challenge(
            &registration.challenge_id,
            ChallengeKind::Registration,
            finish.client_origin,
            &registration.challenge,
            &registration.user_id,
        )?;
        self.validate_client_data(
            finish.client_data_json,
            "webauthn.create",
            &registration.challenge,
            finish.client_origin,
        )?;
        self.validate_authenticator_data(finish.authenticator_data, finish.sign_count)?;
        verify_es256(
            &finish.public_key,
            finish.authenticator_data,
            finish.client_data_json,
            finish.signature,
        )?;

        let id = finish.credential_id;
        let cred = WebAuthnCredential {
            id: id.clone(),
            user_id: registration.user_id.clone(),
            public_key: finish.public_key,
            sign_count: finish.sign_count,
            origin: self.origin.clone(),
            revoked: false,
        };
        {
            let mut creds = self.credentials.lock().expect("poison");
            let mut by_user = self.by_user.lock().expect("poison");
            creds.insert(id.clone(), cred.clone());
            by_user
                .entry(registration.user_id.clone())
                .or_default()
                .push(id);
        }
        Ok(cred)
    }

    pub fn finish_assertion(
        &self,
        assertion: &WebAuthnAssertionRequest,
        finish: AssertionFinish<'_>,
    ) -> Result<WebAuthnCredential, WebAuthnError> {
        self.consume_challenge(
            &assertion.challenge_id,
            ChallengeKind::Assertion,
            finish.client_origin,
            &assertion.challenge,
            &assertion.user_id,
        )?;
        if !assertion
            .allow_credential_ids
            .iter()
            .any(|id| id == finish.credential_id)
        {
            return Err(WebAuthnError::NotAllowed);
        }

        let public_key = {
            let creds = self.credentials.lock().expect("poison");
            let cred = creds
                .get(finish.credential_id)
                .ok_or(WebAuthnError::NotFound)?;
            if cred.revoked {
                return Err(WebAuthnError::Revoked);
            }
            if finish.sign_count <= cred.sign_count {
                return Err(WebAuthnError::CounterRegression);
            }
            cred.public_key.clone()
        };

        self.validate_client_data(
            finish.client_data_json,
            "webauthn.get",
            &assertion.challenge,
            finish.client_origin,
        )?;
        self.validate_authenticator_data(finish.authenticator_data, finish.sign_count)?;
        verify_es256(
            &public_key,
            finish.authenticator_data,
            finish.client_data_json,
            finish.signature,
        )?;

        let mut creds = self.credentials.lock().expect("poison");
        let cred = creds
            .get_mut(finish.credential_id)
            .ok_or(WebAuthnError::NotFound)?;
        if cred.revoked {
            return Err(WebAuthnError::Revoked);
        }
        if finish.sign_count <= cred.sign_count {
            return Err(WebAuthnError::CounterRegression);
        }
        cred.sign_count = finish.sign_count;
        Ok(cred.clone())
    }

    pub fn revoke_credential(&self, credential_id: &str) -> Result<(), WebAuthnError> {
        let mut creds = self.credentials.lock().expect("poison");
        let cred = creds
            .get_mut(credential_id)
            .ok_or(WebAuthnError::NotFound)?;
        cred.revoked = true;
        Ok(())
    }

    pub fn credential(&self, credential_id: &str) -> Option<WebAuthnCredential> {
        self.credentials
            .lock()
            .expect("poison")
            .get(credential_id)
            .cloned()
    }

    /// Import durable credentials (e.g. from Postgres) before assertion ceremonies.
    pub fn upsert_credential(&self, cred: WebAuthnCredential) {
        let id = cred.id.clone();
        let user_id = cred.user_id.clone();
        let mut creds = self.credentials.lock().expect("poison");
        let mut by_user = self.by_user.lock().expect("poison");
        creds.insert(id.clone(), cred);
        let entry = by_user.entry(user_id).or_default();
        if !entry.iter().any(|x| x == &id) {
            entry.push(id);
        }
    }

    fn consume_challenge(
        &self,
        challenge_id: &str,
        kind: ChallengeKind,
        client_origin: &str,
        expected_challenge: &[u8],
        user_id: &str,
    ) -> Result<(), WebAuthnError> {
        let mut challenges = self.challenges.lock().expect("poison");
        let pending = challenges
            .get_mut(challenge_id)
            .ok_or(WebAuthnError::UnknownChallenge)?;
        if pending.used {
            return Err(WebAuthnError::ChallengeReuse);
        }
        if pending.kind != kind {
            return Err(WebAuthnError::UnknownChallenge);
        }
        if unix_now().saturating_sub(pending.created_at_unix) > CHALLENGE_TTL_SECS {
            return Err(WebAuthnError::ChallengeExpired);
        }
        if client_origin != pending.origin || client_origin != self.origin {
            return Err(WebAuthnError::OriginMismatch);
        }
        if pending.rp_id != self.rp_id {
            return Err(WebAuthnError::RpIdMismatch);
        }
        if pending.user_id != user_id {
            return Err(WebAuthnError::NotAllowed);
        }
        if pending.challenge != expected_challenge {
            return Err(WebAuthnError::UnknownChallenge);
        }
        pending.used = true;
        Ok(())
    }

    fn validate_client_data(
        &self,
        client_data_json: &[u8],
        expected_type: &str,
        challenge: &[u8],
        client_origin: &str,
    ) -> Result<(), WebAuthnError> {
        let value: serde_json::Value = serde_json::from_slice(client_data_json)
            .map_err(|e| WebAuthnError::Message(e.to_string()))?;
        let ty = value
            .get("type")
            .and_then(|v| v.as_str())
            .ok_or_else(|| WebAuthnError::Message("missing clientData type".into()))?;
        if ty != expected_type {
            return Err(WebAuthnError::Message("clientData type mismatch".into()));
        }
        let origin = value
            .get("origin")
            .and_then(|v| v.as_str())
            .ok_or(WebAuthnError::OriginMismatch)?;
        if origin != client_origin || origin != self.origin {
            return Err(WebAuthnError::OriginMismatch);
        }
        let ch = value
            .get("challenge")
            .and_then(|v| v.as_str())
            .ok_or_else(|| WebAuthnError::Message("missing challenge".into()))?;
        let decoded = URL_SAFE_NO_PAD
            .decode(ch)
            .map_err(|e| WebAuthnError::Message(e.to_string()))?;
        if decoded != challenge {
            return Err(WebAuthnError::Message("challenge mismatch".into()));
        }
        Ok(())
    }

    fn validate_authenticator_data(
        &self,
        authenticator_data: &[u8],
        sign_count: u32,
    ) -> Result<(), WebAuthnError> {
        if authenticator_data.len() < 37 {
            return Err(WebAuthnError::Message("authenticatorData too short".into()));
        }
        let rp_hash = Sha256::digest(self.rp_id.as_bytes());
        if authenticator_data[..32] != rp_hash[..] {
            return Err(WebAuthnError::RpIdMismatch);
        }
        let mut count_bytes = [0u8; 4];
        count_bytes.copy_from_slice(&authenticator_data[33..37]);
        let counted = u32::from_be_bytes(count_bytes);
        if counted != sign_count {
            return Err(WebAuthnError::Message("signCount mismatch".into()));
        }
        Ok(())
    }
}

fn verify_es256(
    public_key: &[u8],
    authenticator_data: &[u8],
    client_data_json: &[u8],
    signature: &[u8],
) -> Result<(), WebAuthnError> {
    let verifying = VerifyingKey::from_sec1_bytes(public_key)
        .map_err(|e| WebAuthnError::Message(e.to_string()))?;
    let mut msg = authenticator_data.to_vec();
    msg.extend_from_slice(&Sha256::digest(client_data_json));
    let sig = Signature::from_der(signature)
        .or_else(|_| Signature::from_slice(signature))
        .map_err(|e| WebAuthnError::Message(e.to_string()))?;
    verifying
        .verify(&msg, &sig)
        .map_err(|_| WebAuthnError::InvalidSignature)
}

fn random_bytes(len: usize) -> Vec<u8> {
    use rand_core::{OsRng, RngCore};
    let mut buf = vec![0u8; len];
    OsRng.fill_bytes(&mut buf);
    buf
}

fn b64url(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn client_data_json(ty: &str, challenge: &[u8], origin: &str) -> Vec<u8> {
    serde_json::json!({
        "type": ty,
        "challenge": b64url(challenge),
        "origin": origin,
        "crossOrigin": false,
    })
    .to_string()
    .into_bytes()
}

fn authenticator_data(rp_id: &str, sign_count: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(37);
    out.extend_from_slice(&Sha256::digest(rp_id.as_bytes()));
    out.push(0x05); // UP | UV
    out.extend_from_slice(&sign_count.to_be_bytes());
    out
}

/// Soft authenticator for unit tests and local demos.
pub struct WebAuthnTestAuthenticator {
    signing_key: SigningKey,
    credential_id: String,
    next_count: u32,
}

impl WebAuthnTestAuthenticator {
    pub fn new() -> Self {
        Self {
            signing_key: SigningKey::random(&mut P256OsRng),
            credential_id: Uuid::new_v4().to_string(),
            next_count: 1,
        }
    }

    pub fn public_key_bytes(&self) -> Vec<u8> {
        self.signing_key
            .verifying_key()
            .to_encoded_point(false)
            .as_bytes()
            .to_vec()
    }

    pub fn finish_registration(
        &mut self,
        service: &WebAuthnService,
        registration: &WebAuthnRegistration,
        client_origin: &str,
    ) -> Result<WebAuthnCredential, WebAuthnError> {
        let client_data =
            client_data_json("webauthn.create", &registration.challenge, client_origin);
        let auth_data = authenticator_data(&registration.rp_id, self.next_count);
        let signature = self.sign(&auth_data, &client_data);
        let cred = service.finish_registration(
            registration,
            RegistrationFinish {
                client_origin,
                credential_id: self.credential_id.clone(),
                public_key: self.public_key_bytes(),
                sign_count: self.next_count,
                client_data_json: &client_data,
                authenticator_data: &auth_data,
                signature: &signature,
            },
        )?;
        self.next_count = self.next_count.saturating_add(1);
        Ok(cred)
    }

    /// Build assertion client bytes without consuming the RP challenge (HTTP handler tests).
    pub fn client_assertion_parts(
        &self,
        assertion: &WebAuthnAssertionRequest,
        sign_count: u32,
    ) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let client_data = client_data_json("webauthn.get", &assertion.challenge, &assertion.origin);
        let auth_data = authenticator_data(&assertion.rp_id, sign_count);
        let signature = self.sign(&auth_data, &client_data);
        (client_data, auth_data, signature)
    }

    pub fn finish_assertion(
        &mut self,
        service: &WebAuthnService,
        assertion: &WebAuthnAssertionRequest,
        credential_id: &str,
        sign_count: u32,
    ) -> Result<WebAuthnCredential, WebAuthnError> {
        let (client_data, auth_data, signature) =
            self.client_assertion_parts(assertion, sign_count);
        let cred = service.finish_assertion(
            assertion,
            AssertionFinish {
                client_origin: &assertion.origin,
                credential_id,
                sign_count,
                client_data_json: &client_data,
                authenticator_data: &auth_data,
                signature: &signature,
            },
        )?;
        self.next_count = sign_count.saturating_add(1);
        Ok(cred)
    }

    fn sign(&self, authenticator_data: &[u8], client_data_json: &[u8]) -> Vec<u8> {
        let mut msg = authenticator_data.to_vec();
        msg.extend_from_slice(&Sha256::digest(client_data_json));
        let sig: Signature = self.signing_key.sign(&msg);
        sig.to_der().as_bytes().to_vec()
    }
}

impl Default for WebAuthnTestAuthenticator {
    fn default() -> Self {
        Self::new()
    }
}
