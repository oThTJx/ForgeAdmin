//! W8-2b: the envelope store seals at rest and honours the rotation window.

use std::sync::{Arc, Mutex};

use forge_secret::envelope::KeyRing;
use forge_secret::{
    EnvelopeSecretStore, MemorySecretStore, SecretError, SecretRef, SecretStore, SecretString,
};

struct RecordingStore {
    inner: forge_secret::CompositeSecretStore,
    writes: Mutex<Vec<String>>,
}

impl RecordingStore {
    fn new() -> Self {
        Self {
            inner: forge_secret::CompositeSecretStore::new(
                forge_secret::EnvSecretStore::new(),
                MemorySecretStore::default(),
            ),
            writes: Mutex::new(Vec::new()),
        }
    }
}

#[async_trait::async_trait]
impl SecretStore for RecordingStore {
    async fn resolve(&self, reference: &SecretRef) -> Result<SecretString, SecretError> {
        self.inner.resolve(reference).await
    }

    async fn put(&self, reference: &SecretRef, value: SecretString) -> Result<(), SecretError> {
        self.writes
            .lock()
            .expect("writes")
            .push(value.reveal().to_string());
        self.inner.put(reference, value).await
    }

    async fn delete(&self, reference: &SecretRef) -> Result<(), SecretError> {
        self.inner.delete(reference).await
    }

    async fn exists(&self, reference: &SecretRef) -> Result<bool, SecretError> {
        self.inner.exists(reference).await
    }
}

#[tokio::test]
async fn values_are_sealed_at_rest_and_resolve_returns_plaintext() {
    let backing = Arc::new(RecordingStore::new());
    let store = EnvelopeSecretStore::new(backing.clone(), KeyRing::new(1, [7u8; 32]));
    let reference = SecretRef::vault("ai/credential/x");
    store
        .put(&reference, SecretString::new("sk-live-secret"))
        .await
        .unwrap();

    // What the backing store received must not contain the plaintext.
    let writes = backing.writes.lock().expect("writes").clone();
    assert_eq!(writes.len(), 1);
    assert!(!writes[0].contains("sk-live-secret"));

    let resolved = store.resolve(&reference).await.unwrap();
    assert_eq!(resolved.reveal(), "sk-live-secret");
}

#[tokio::test]
async fn rotation_window_controls_old_ciphertext() {
    let backing = Arc::new(RecordingStore::new());
    let store = EnvelopeSecretStore::new(backing.clone(), KeyRing::new(1, [1u8; 32]));
    let reference = SecretRef::vault("ai/credential/old");
    store
        .put(&reference, SecretString::new("old-value"))
        .await
        .unwrap();

    let until = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 60;
    store.rotate(2, [2u8; 32], until).await.expect("rotate");
    // Window still open.
    assert_eq!(
        store.resolve(&reference).await.unwrap().reveal(),
        "old-value"
    );
}

#[tokio::test]
async fn tampered_ciphertext_is_rejected_without_leaking_plaintext() {
    let backing = Arc::new(RecordingStore::new());
    let store = EnvelopeSecretStore::new(backing.clone(), KeyRing::new(1, [9u8; 32]));
    let reference = SecretRef::vault("ai/credential/bad");
    store
        .put(&reference, SecretString::new("sk-tamper-secret"))
        .await
        .unwrap();
    // Overwrite with garbage behind the envelope's back.
    forge_secret::SecretStore::put(
        &*backing,
        &reference,
        SecretString::new("not-a-sealed-value"),
    )
    .await
    .unwrap();
    let error = store.resolve(&reference).await.unwrap_err();
    let message = format!("{error:?}");
    assert!(
        !message.contains("sk-tamper-secret"),
        "unexpected leak: {message}"
    );
}

#[tokio::test]
async fn environment_references_pass_through_unsealed() {
    // Environment references are read-only configuration: the envelope must
    // delegate them verbatim instead of trying to base64-decode the env value.
    std::env::set_var("FORGE_ENVELOPE_PASSTHROUGH_TEST", "plain-env-value");
    let backing = Arc::new(RecordingStore::new());
    let store = EnvelopeSecretStore::new(backing, KeyRing::new(1, [3u8; 32]));
    let reference = SecretRef::env("FORGE_ENVELOPE_PASSTHROUGH_TEST");
    assert_eq!(
        store.resolve(&reference).await.unwrap().reveal(),
        "plain-env-value"
    );
    std::env::remove_var("FORGE_ENVELOPE_PASSTHROUGH_TEST");
}
