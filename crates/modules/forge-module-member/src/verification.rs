//! Verification-code normalization, secrets, challenges, and rate limits.

use async_trait::async_trait;
use forge_module_messaging_api::VerificationDeliveryMode;
pub use forge_module_messaging_api::VerificationChannel;
use hmac::{Hmac, Mac};
use rand_core::{OsRng, RngCore};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::Arc;
use subtle::ConstantTimeEq;
use thiserror::Error;

pub const CHALLENGE_TTL_SECS: u64 = 300;
pub const RESEND_COOLDOWN_SECS: u64 = 60;
pub const MAX_WRONG_ATTEMPTS: u8 = 5;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum VerificationError {
    #[error("invalid verification destination: {0}")]
    InvalidDestination(String),
    #[error("verification code requested too soon")]
    TooSoon,
    #[error("rate limited: {0}")]
    RateLimited(String),
    #[error("verification store: {0}")]
    Store(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationDestination {
    channel: VerificationChannel,
    normalized: String,
}

impl VerificationDestination {
    pub fn parse(
        channel: VerificationChannel,
        raw: &str,
    ) -> Result<Self, VerificationError> {
        let normalized = match channel {
            VerificationChannel::Email => {
                let email = raw.trim().to_ascii_lowercase();
                if !email_address::EmailAddress::is_valid(&email) {
                    return Err(VerificationError::InvalidDestination(
                        "invalid email address".into(),
                    ));
                }
                email
            }
            VerificationChannel::Sms => normalize_mobile(raw)?,
        };
        Ok(Self { channel, normalized })
    }

    pub fn channel(&self) -> VerificationChannel {
        self.channel
    }

    pub fn normalized(&self) -> &str {
        &self.normalized
    }
}

fn normalize_mobile(raw: &str) -> Result<String, VerificationError> {
    let mut normalized = String::with_capacity(raw.len());
    for character in raw.trim().chars() {
        if character.is_ascii_digit() {
            normalized.push(character);
        } else if character == '+' && normalized.is_empty() {
            normalized.push(character);
        } else if matches!(character, ' ' | '-' | '(' | ')' | '.') {
            continue;
        } else {
            return Err(VerificationError::InvalidDestination(
                "invalid mobile number".into(),
            ));
        }
    }
    let digits = normalized.strip_prefix('+').unwrap_or(&normalized);
    if digits.len() < 6 || digits.len() > 15 {
        return Err(VerificationError::InvalidDestination(
            "invalid mobile number".into(),
        ));
    }
    Ok(normalized)
}

pub trait VerificationCodeGenerator: Send + Sync {
    fn generate(&self) -> Result<String, VerificationError>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct OsVerificationCodeGenerator;

impl VerificationCodeGenerator for OsVerificationCodeGenerator {
    fn generate(&self) -> Result<String, VerificationError> {
        let limit = 1_000_000u32;
        let threshold = u32::MAX - (u32::MAX % limit);
        let mut rng = OsRng;
        loop {
            let value = rng.next_u32();
            if value < threshold {
                return Ok(format!("{:06}", value % limit));
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct VerificationSecret {
    key: [u8; 32],
}

impl VerificationSecret {
    pub fn new(pepper: &[u8]) -> Self {
        assert!(!pepper.is_empty(), "verification pepper must not be empty");
        let digest = Sha256::digest(pepper);
        let mut key = [0u8; 32];
        key.copy_from_slice(&digest);
        Self { key }
    }

    pub fn destination_key(&self, destination: &VerificationDestination) -> String {
        self.mac(format!(
            "{}\0{}",
            destination.channel.as_str(),
            destination.normalized
        ))
    }

    pub fn code_hash(&self, destination: &VerificationDestination, code: &str) -> String {
        self.mac(format!(
            "forge.verification-code\0{}\0{}\0{code}",
            destination.channel.as_str(),
            destination.normalized
        ))
    }

    fn mac(&self, message: String) -> String {
        let mut mac = HmacSha256::new_from_slice(&self.key).expect("32-byte HMAC key");
        mac.update(message.as_bytes());
        hex::encode(mac.finalize().into_bytes())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChallengeVerification {
    Verified,
    Invalid { remaining_attempts: u8 },
    NotFound,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IssuedChallenge {
    pub mode: VerificationDeliveryMode,
    pub expires_at: u64,
}

#[async_trait]
pub trait VerificationChallengeStore: Send + Sync {
    async fn issue(
        &self,
        channel: VerificationChannel,
        destination_key: String,
        code_hash: String,
        mode: VerificationDeliveryMode,
        now: u64,
    ) -> Result<IssuedChallenge, VerificationError>;

    async fn record_provider_request_id(
        &self,
        channel: VerificationChannel,
        destination_key: &str,
        request_id: &str,
    ) -> Result<(), VerificationError>;

    async fn verify_and_consume(
        &self,
        channel: VerificationChannel,
        destination_key: &str,
        candidate_code_hash: &str,
        now: u64,
    ) -> Result<ChallengeVerification, VerificationError>;

    async fn delete(
        &self,
        channel: VerificationChannel,
        destination_key: &str,
    ) -> Result<(), VerificationError>;
}

#[async_trait]
pub trait VerificationRateLimitStore: Send + Sync {
    async fn hit(
        &self,
        scope_key: &str,
        max: usize,
        window_secs: u64,
        now: u64,
    ) -> Result<(), VerificationError>;
}

#[derive(Debug, Clone)]
struct MemoryChallenge {
    code_hash: String,
    attempts: u8,
    provider_request_id: Option<String>,
    expires_at: u64,
    last_sent_at: u64,
}

#[derive(Default)]
pub struct MemoryVerificationChallengeStore {
    challenges: tokio::sync::Mutex<BTreeMap<String, MemoryChallenge>>,
}

impl MemoryVerificationChallengeStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn key(channel: VerificationChannel, destination_key: &str) -> String {
        format!("{}:{destination_key}", channel.as_str())
    }
}

#[async_trait]
impl VerificationChallengeStore for MemoryVerificationChallengeStore {
    async fn issue(
        &self,
        channel: VerificationChannel,
        destination_key: String,
        code_hash: String,
        mode: VerificationDeliveryMode,
        now: u64,
    ) -> Result<IssuedChallenge, VerificationError> {
        let key = Self::key(channel, &destination_key);
        let mut challenges = self.challenges.lock().await;
        if let Some(existing) = challenges.get(&key) {
            if now < existing.last_sent_at.saturating_add(RESEND_COOLDOWN_SECS) {
                return Err(VerificationError::TooSoon);
            }
        }
        let expires_at = now + CHALLENGE_TTL_SECS;
        challenges.insert(
            key,
            MemoryChallenge {
                code_hash,
                attempts: 0,
                provider_request_id: None,
                expires_at,
                last_sent_at: now,
            },
        );
        Ok(IssuedChallenge { mode, expires_at })
    }

    async fn record_provider_request_id(
        &self,
        channel: VerificationChannel,
        destination_key: &str,
        request_id: &str,
    ) -> Result<(), VerificationError> {
        let key = Self::key(channel, destination_key);
        let mut challenges = self.challenges.lock().await;
        let challenge = challenges
            .get_mut(&key)
            .ok_or_else(|| VerificationError::Store("challenge not found".into()))?;
        challenge.provider_request_id = Some(request_id.to_string());
        Ok(())
    }

    async fn verify_and_consume(
        &self,
        channel: VerificationChannel,
        destination_key: &str,
        candidate_code_hash: &str,
        now: u64,
    ) -> Result<ChallengeVerification, VerificationError> {
        let key = Self::key(channel, destination_key);
        let mut challenges = self.challenges.lock().await;
        let Some(challenge) = challenges.get(&key) else {
            return Ok(ChallengeVerification::NotFound);
        };
        if now >= challenge.expires_at {
            challenges.remove(&key);
            return Ok(ChallengeVerification::NotFound);
        }
        if challenge
            .code_hash
            .as_bytes()
            .ct_eq(candidate_code_hash.as_bytes())
            .into()
        {
            challenges.remove(&key);
            return Ok(ChallengeVerification::Verified);
        }
        let challenge = challenges.get_mut(&key).expect("challenge remains present");
        challenge.attempts = challenge.attempts.saturating_add(1);
        if challenge.attempts >= MAX_WRONG_ATTEMPTS {
            challenges.remove(&key);
            return Ok(ChallengeVerification::NotFound);
        }
        Ok(ChallengeVerification::Invalid {
            remaining_attempts: MAX_WRONG_ATTEMPTS - challenge.attempts,
        })
    }

    async fn delete(
        &self,
        channel: VerificationChannel,
        destination_key: &str,
    ) -> Result<(), VerificationError> {
        self.challenges
            .lock()
            .await
            .remove(&Self::key(channel, destination_key));
        Ok(())
    }
}

pub type SharedVerificationChallengeStore = Arc<dyn VerificationChallengeStore>;

#[derive(Default)]
pub struct MemoryVerificationRateLimitStore {
    windows: tokio::sync::Mutex<BTreeMap<String, (u64, usize)>>,
}

impl MemoryVerificationRateLimitStore {
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl VerificationRateLimitStore for MemoryVerificationRateLimitStore {
    async fn hit(
        &self,
        scope_key: &str,
        max: usize,
        window_secs: u64,
        now: u64,
    ) -> Result<(), VerificationError> {
        let mut windows = self.windows.lock().await;
        let entry = windows.entry(scope_key.to_string()).or_insert((now, 0));
        if now >= entry.0.saturating_add(window_secs) {
            *entry = (now, 0);
        }
        if entry.1 >= max {
            return Err(VerificationError::RateLimited(format!(
                "max {max} per {window_secs}s"
            )));
        }
        entry.1 += 1;
        Ok(())
    }
}

pub type SharedVerificationRateLimitStore = Arc<dyn VerificationRateLimitStore>;
