//! Platform secret seam: `SecretRef` + async `SecretStore`.
//!
//! Reuses [`forge_config::SecretString`] so secrets redact consistently across
//! config and AI credential paths. Integrations vault is one backend; AI must
//! not depend on the full Integrations module.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use forge_kernel::HotSwap;
use serde::{Deserialize, Serialize};

pub use forge_config::SecretString;
pub mod envelope;

/// Seals every value with the AEAD envelope before handing it to `inner`.
///
/// Rotation is a first-class operation: the previous key stays usable for
/// decryption only until its window ends.
pub struct EnvelopeSecretStore {
    inner: Arc<dyn SecretStore>,
    ring: std::sync::RwLock<envelope::KeyRing>,
}

impl EnvelopeSecretStore {
    pub fn new(inner: Arc<dyn SecretStore>, ring: envelope::KeyRing) -> Self {
        Self {
            inner,
            ring: std::sync::RwLock::new(ring),
        }
    }

    pub async fn rotate(
        &self,
        version: u32,
        key: [u8; 32],
        previous_valid_until_unix: u64,
    ) -> Result<(), SecretError> {
        let mut ring = self
            .ring
            .write()
            .map_err(|_| SecretError::new("SECRET_KEYRING_POISONED", "key ring lock poisoned"))?;
        ring.rotate(version, key, previous_valid_until_unix);
        Ok(())
    }
}

fn envelope_now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_secs())
        .unwrap_or(0)
}

#[async_trait]
impl SecretStore for EnvelopeSecretStore {
    async fn resolve(&self, reference: &SecretRef) -> Result<SecretString, SecretError> {
        // Environment references are plain configuration, not stored secrets:
        // sealing only applies to vault paths, so a deployment can keep using
        // env-provided credentials with the envelope enabled.
        if !matches!(reference, SecretRef::Vault(_)) {
            return self.inner.resolve(reference).await;
        }
        use base64::Engine;
        let sealed = self.inner.resolve(reference).await?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(sealed.reveal().as_bytes())
            .map_err(|_| {
                SecretError::new("SECRET_DECRYPT_FAILED", "sealed value is not valid base64")
            })?;
        let plain = {
            let ring = self.ring.read().map_err(|_| {
                SecretError::new("SECRET_KEYRING_POISONED", "key ring lock poisoned")
            })?;
            ring.open(&bytes, envelope_now_unix()).map_err(|error| {
                SecretError::new(error.as_str(), "sealed value could not be opened")
            })?
        };
        let plain = String::from_utf8(plain).map_err(|_| {
            SecretError::new("SECRET_DECRYPT_FAILED", "secret is not valid UTF-8")
        })?;
        Ok(SecretString::new(plain))
    }

    async fn put(&self, reference: &SecretRef, value: SecretString) -> Result<(), SecretError> {
        if !matches!(reference, SecretRef::Vault(_)) {
            return self.inner.put(reference, value).await;
        }
        use base64::Engine;
        let sealed = {
            let ring = self.ring.read().map_err(|_| {
                SecretError::new("SECRET_KEYRING_POISONED", "key ring lock poisoned")
            })?;
            ring.seal(value.reveal().as_bytes())
                .map_err(|error| SecretError::new(error.as_str(), "secret could not be sealed"))?
        };
        let encoded = base64::engine::general_purpose::STANDARD.encode(sealed);
        self.inner.put(reference, SecretString::new(encoded)).await
    }

    async fn delete(&self, reference: &SecretRef) -> Result<(), SecretError> {
        self.inner.delete(reference).await
    }

    async fn exists(&self, reference: &SecretRef) -> Result<bool, SecretError> {
        self.inner.exists(reference).await
    }
}

/// Reference to secret material — never carries the secret itself.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretRef {
    /// Vault path such as `ai/credential/<id>`.
    Vault(String),
    /// Process environment variable name.
    Env(String),
}

impl SecretRef {
    pub fn vault(path: impl Into<String>) -> Self {
        Self::Vault(path.into())
    }

    pub fn env(name: impl Into<String>) -> Self {
        Self::Env(name.into())
    }
}

/// Build the canonical vault path for an AI credential id.
pub fn credential_vault_ref(credential_id: &str) -> SecretRef {
    SecretRef::Vault(format!("ai/credential/{credential_id}"))
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{code}: {message}")]
pub struct SecretError {
    code: &'static str,
    message: String,
}

impl SecretError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn code(&self) -> &'static str {
        self.code
    }

    pub fn not_found(reference: &SecretRef) -> Self {
        Self::new(
            "SECRET_NOT_FOUND",
            match reference {
                SecretRef::Env(name) => format!("env `{name}` is not set"),
                SecretRef::Vault(path) => format!("vault `{path}` was not found"),
            },
        )
    }

    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new("SECRET_UNSUPPORTED", message)
    }

    pub fn write_failed(message: impl Into<String>) -> Self {
        Self::new("SECRET_WRITE_FAILED", message)
    }
}

/// Async secret backend used by AI credential pools and Admin writes.
#[async_trait]
pub trait SecretStore: Send + Sync {
    async fn resolve(&self, reference: &SecretRef) -> Result<SecretString, SecretError>;
    async fn put(&self, reference: &SecretRef, value: SecretString) -> Result<(), SecretError>;
    async fn delete(&self, reference: &SecretRef) -> Result<(), SecretError>;
    async fn exists(&self, reference: &SecretRef) -> Result<bool, SecretError>;
}

/// Host-bound secret store slot (fail-closed when AI is enabled).
#[derive(Clone)]
pub struct SecretStoreSlot(pub Arc<dyn SecretStore>);

impl SecretStoreSlot {
    pub fn new(store: Arc<dyn SecretStore>) -> Self {
        Self(store)
    }

    pub fn get(&self) -> Arc<dyn SecretStore> {
        self.0.clone()
    }
}

/// Read-only environment resolver for bootstrap / CI.
#[derive(Debug, Default, Clone, Copy)]
pub struct EnvSecretStore;

impl EnvSecretStore {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl SecretStore for EnvSecretStore {
    async fn resolve(&self, reference: &SecretRef) -> Result<SecretString, SecretError> {
        match reference {
            SecretRef::Env(name) => match std::env::var(name) {
                Ok(value) if !value.is_empty() => Ok(SecretString::new(value)),
                _ => Err(SecretError::not_found(reference)),
            },
            SecretRef::Vault(_) => Err(SecretError::unsupported(
                "EnvSecretStore cannot resolve vault refs",
            )),
        }
    }

    async fn put(&self, reference: &SecretRef, _value: SecretString) -> Result<(), SecretError> {
        match reference {
            SecretRef::Env(_) => Err(SecretError::unsupported(
                "environment secrets are read-only",
            )),
            SecretRef::Vault(_) => Err(SecretError::unsupported(
                "EnvSecretStore cannot write vault refs",
            )),
        }
    }

    async fn delete(&self, reference: &SecretRef) -> Result<(), SecretError> {
        match reference {
            SecretRef::Env(_) => Err(SecretError::unsupported(
                "environment secrets are read-only",
            )),
            SecretRef::Vault(_) => Err(SecretError::unsupported(
                "EnvSecretStore cannot delete vault refs",
            )),
        }
    }

    async fn exists(&self, reference: &SecretRef) -> Result<bool, SecretError> {
        match reference {
            SecretRef::Env(name) => Ok(std::env::var_os(name).is_some_and(|v| !v.is_empty())),
            SecretRef::Vault(_) => Ok(false),
        }
    }
}

/// In-memory vault used for tests and as the Integrations AI vault backend.
#[derive(Clone, Default)]
pub struct MemorySecretStore {
    inner: Arc<Mutex<BTreeMap<String, String>>>,
}

impl MemorySecretStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn shared_map(&self) -> Arc<Mutex<BTreeMap<String, String>>> {
        self.inner.clone()
    }
}

#[async_trait]
impl SecretStore for MemorySecretStore {
    async fn resolve(&self, reference: &SecretRef) -> Result<SecretString, SecretError> {
        match reference {
            SecretRef::Vault(path) => {
                let guard = self.inner.lock().expect("secret map poisoned");
                guard
                    .get(path)
                    .cloned()
                    .map(SecretString::new)
                    .ok_or_else(|| SecretError::not_found(reference))
            }
            SecretRef::Env(_) => Err(SecretError::unsupported(
                "MemorySecretStore cannot resolve env refs",
            )),
        }
    }

    async fn put(&self, reference: &SecretRef, value: SecretString) -> Result<(), SecretError> {
        match reference {
            SecretRef::Vault(path) => {
                let mut guard = self.inner.lock().expect("secret map poisoned");
                guard.insert(path.clone(), value.reveal().to_string());
                Ok(())
            }
            SecretRef::Env(_) => Err(SecretError::unsupported(
                "MemorySecretStore cannot write env refs",
            )),
        }
    }

    async fn delete(&self, reference: &SecretRef) -> Result<(), SecretError> {
        match reference {
            SecretRef::Vault(path) => {
                let mut guard = self.inner.lock().expect("secret map poisoned");
                guard.remove(path);
                Ok(())
            }
            SecretRef::Env(_) => Err(SecretError::unsupported(
                "MemorySecretStore cannot delete env refs",
            )),
        }
    }

    async fn exists(&self, reference: &SecretRef) -> Result<bool, SecretError> {
        match reference {
            SecretRef::Vault(path) => {
                let guard = self.inner.lock().expect("secret map poisoned");
                Ok(guard.contains_key(path))
            }
            SecretRef::Env(_) => Ok(false),
        }
    }
}

/// Env first for `SecretRef::Env`, vault backend for `SecretRef::Vault`.
pub struct CompositeSecretStore {
    env: EnvSecretStore,
    vault: Arc<dyn SecretStore>,
}

impl CompositeSecretStore {
    pub fn new(env: EnvSecretStore, vault: impl SecretStore + 'static) -> Self {
        Self {
            env,
            vault: Arc::new(vault),
        }
    }

    pub fn from_arc(env: EnvSecretStore, vault: Arc<dyn SecretStore>) -> Self {
        Self { env, vault }
    }
}

#[async_trait]
impl SecretStore for CompositeSecretStore {
    async fn resolve(&self, reference: &SecretRef) -> Result<SecretString, SecretError> {
        match reference {
            SecretRef::Env(_) => self.env.resolve(reference).await,
            SecretRef::Vault(_) => self.vault.resolve(reference).await,
        }
    }

    async fn put(&self, reference: &SecretRef, value: SecretString) -> Result<(), SecretError> {
        match reference {
            SecretRef::Env(_) => self.env.put(reference, value).await,
            SecretRef::Vault(_) => self.vault.put(reference, value).await,
        }
    }

    async fn delete(&self, reference: &SecretRef) -> Result<(), SecretError> {
        match reference {
            SecretRef::Env(_) => self.env.delete(reference).await,
            SecretRef::Vault(_) => self.vault.delete(reference).await,
        }
    }

    async fn exists(&self, reference: &SecretRef) -> Result<bool, SecretError> {
        match reference {
            SecretRef::Env(_) => self.env.exists(reference).await,
            SecretRef::Vault(_) => self.vault.exists(reference).await,
        }
    }
}

/// Hot-swappable store handle for host wiring.
pub type SharedSecretStore = Arc<HotSwap<Arc<dyn SecretStore>>>;

pub fn shared_secret_store(initial: Arc<dyn SecretStore>) -> SharedSecretStore {
    HotSwap::shared(Arc::new(initial))
}
