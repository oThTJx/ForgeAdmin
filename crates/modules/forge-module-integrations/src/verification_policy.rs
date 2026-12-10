//! Channel-scoped verification test policy and encrypted test inbox.

use async_trait::async_trait;
use forge_auth::{AesGcmSecretCipher, SecretCipher};
use forge_module_messaging_api::{normalize_verification_destination, VerificationChannel};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerificationPolicy {
    pub channel: VerificationChannel,
    pub test_mode: bool,
    pub test_recipients: Vec<String>,
}

impl VerificationPolicy {
    pub fn try_new(
        channel: VerificationChannel,
        test_mode: bool,
        test_recipients: Vec<String>,
    ) -> Result<Self, String> {
        let mut recipients = BTreeSet::new();
        for raw in test_recipients {
            recipients.insert(normalize_verification_destination(channel, &raw)?);
        }
        Ok(Self {
            channel,
            test_mode,
            test_recipients: recipients.into_iter().collect(),
        })
    }
}

#[async_trait]
pub trait VerificationPolicyStore: Send + Sync {
    async fn get(&self, channel: VerificationChannel) -> Result<VerificationPolicy, String>;
    async fn put(&self, policy: VerificationPolicy) -> Result<VerificationPolicy, String>;
}

#[derive(Default)]
pub struct MemoryVerificationPolicyStore {
    policies: tokio::sync::Mutex<BTreeMap<&'static str, VerificationPolicy>>,
}

impl MemoryVerificationPolicyStore {
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl VerificationPolicyStore for MemoryVerificationPolicyStore {
    async fn get(&self, channel: VerificationChannel) -> Result<VerificationPolicy, String> {
        Ok(self
            .policies
            .lock()
            .await
            .get(channel.as_str())
            .cloned()
            .unwrap_or_else(|| {
                VerificationPolicy::try_new(channel, false, Vec::new())
                    .expect("empty policy is valid")
            }))
    }

    async fn put(&self, policy: VerificationPolicy) -> Result<VerificationPolicy, String> {
        let normalized =
            VerificationPolicy::try_new(policy.channel, policy.test_mode, policy.test_recipients)?;
        self.policies
            .lock()
            .await
            .insert(normalized.channel.as_str(), normalized.clone());
        Ok(normalized)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerificationTestMessage {
    pub id: String,
    pub challenge_key: String,
    pub channel: VerificationChannel,
    pub destination_masked: String,
    pub expires_at: u64,
    pub created_at: u64,
    pub revealed_at: Option<u64>,
    pub revealed_by: Option<String>,
}

#[derive(Clone)]
struct StoredTestMessage {
    message: VerificationTestMessage,
    code_ciphertext: Vec<u8>,
}

#[async_trait]
pub trait VerificationTestInbox: Send + Sync {
    async fn create(
        &self,
        challenge_key: &str,
        channel: VerificationChannel,
        destination: &str,
        code: &str,
        expires_in_secs: u64,
        now: u64,
    ) -> Result<String, String>;
    async fn list(&self, now: u64) -> Result<Vec<VerificationTestMessage>, String>;
    async fn reveal(&self, id: &str, now: u64, actor: &str) -> Result<String, String>;
    async fn delete_by_challenge(&self, challenge_key: &str) -> Result<(), String>;
}

pub struct MemoryVerificationTestInbox {
    cipher: Arc<dyn SecretCipher>,
    messages: tokio::sync::Mutex<BTreeMap<String, StoredTestMessage>>,
}

impl MemoryVerificationTestInbox {
    pub fn with_pepper(pepper: &[u8]) -> Self {
        let digest = Sha256::digest(pepper);
        let mut key = [0u8; 32];
        key.copy_from_slice(&digest);
        Self {
            cipher: Arc::new(AesGcmSecretCipher::new(&key).expect("32-byte cipher key")),
            messages: tokio::sync::Mutex::new(BTreeMap::new()),
        }
    }

    pub async fn ciphertext_for_test(&self, id: &str) -> Result<Vec<u8>, String> {
        self.messages
            .lock()
            .await
            .get(id)
            .map(|stored| stored.code_ciphertext.clone())
            .ok_or_else(|| "test message not found".into())
    }
}

#[async_trait]
impl VerificationTestInbox for MemoryVerificationTestInbox {
    async fn create(
        &self,
        challenge_key: &str,
        channel: VerificationChannel,
        destination: &str,
        code: &str,
        expires_in_secs: u64,
        now: u64,
    ) -> Result<String, String> {
        let id = Uuid::new_v4().to_string();
        let code_ciphertext = self
            .cipher
            .encrypt(code.as_bytes())
            .map_err(|error| error.to_string())?;
        let mut messages = self.messages.lock().await;
        messages.retain(|_, stored| stored.message.challenge_key != challenge_key);
        messages.insert(
            id.clone(),
            StoredTestMessage {
                message: VerificationTestMessage {
                    id: id.clone(),
                    challenge_key: challenge_key.to_string(),
                    channel,
                    destination_masked: mask_destination(channel, destination),
                    expires_at: now + expires_in_secs,
                    created_at: now,
                    revealed_at: None,
                    revealed_by: None,
                },
                code_ciphertext,
            },
        );
        Ok(id)
    }

    async fn list(&self, now: u64) -> Result<Vec<VerificationTestMessage>, String> {
        let mut messages = self.messages.lock().await;
        messages.retain(|_, stored| now < stored.message.expires_at);
        Ok(messages
            .values()
            .map(|stored| stored.message.clone())
            .collect())
    }

    async fn reveal(&self, id: &str, now: u64, actor: &str) -> Result<String, String> {
        let mut messages = self.messages.lock().await;
        let stored = messages
            .get_mut(id)
            .ok_or_else(|| "test message not found".to_string())?;
        if now >= stored.message.expires_at {
            messages.remove(id);
            return Err("test message expired".into());
        }
        let plaintext = self
            .cipher
            .decrypt(&stored.code_ciphertext)
            .map_err(|error| error.to_string())?;
        stored.message.revealed_at = Some(now);
        stored.message.revealed_by = Some(actor.to_string());
        String::from_utf8(plaintext).map_err(|error| error.to_string())
    }

    async fn delete_by_challenge(&self, challenge_key: &str) -> Result<(), String> {
        self.messages
            .lock()
            .await
            .retain(|_, stored| stored.message.challenge_key != challenge_key);
        Ok(())
    }
}

pub(crate) fn mask_destination(channel: VerificationChannel, destination: &str) -> String {
    match channel {
        VerificationChannel::Email => {
            let Some((local, domain)) = destination.split_once('@') else {
                return "***".into();
            };
            format!("{}***@{domain}", local.chars().next().unwrap_or('*'))
        }
        VerificationChannel::Sms => {
            let visible: String = destination
                .chars()
                .rev()
                .take(4)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            format!("***{visible}")
        }
    }
}
