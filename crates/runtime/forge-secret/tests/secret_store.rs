use forge_config::SecretString;
use forge_secret::{
    credential_vault_ref, CompositeSecretStore, EnvSecretStore, MemorySecretStore, SecretError,
    SecretRef, SecretStore,
};

#[test]
fn secret_string_never_leaks_in_debug_or_display() {
    let secret = SecretString::new("super-secret-value");
    let debug = format!("{secret:?}");
    let display = format!("{secret}");
    assert!(!debug.contains("super-secret-value"));
    assert!(!display.contains("super-secret-value"));
    assert!(debug.contains("redacted") || debug.contains("REDACTED") || debug.contains("[redacted]"));
}

#[tokio::test]
async fn missing_env_and_vault_refs_return_stable_errors() {
    let store = CompositeSecretStore::new(
        EnvSecretStore::new(),
        MemorySecretStore::default(),
    );
    let env_err = store
        .resolve(&SecretRef::Env("FORGE_MISSING_AI_KEY_XYZ".into()))
        .await
        .expect_err("missing env");
    assert_eq!(env_err.code(), "SECRET_NOT_FOUND");
    assert!(!format!("{env_err}").contains("sk-"));

    let vault_err = store
        .resolve(&SecretRef::Vault("ai/credential/missing".into()))
        .await
        .expect_err("missing vault");
    assert_eq!(vault_err.code(), "SECRET_NOT_FOUND");
}

#[tokio::test]
async fn vault_round_trip_through_memory_backend() {
    let memory = MemorySecretStore::default();
    let key = credential_vault_ref("cred_1");
    memory
        .put(&key, SecretString::new("sk-test-1"))
        .await
        .unwrap();
    let got = memory.resolve(&key).await.unwrap();
    assert_eq!(got.reveal(), "sk-test-1");
    assert!(memory.exists(&key).await.unwrap());
    memory.delete(&key).await.unwrap();
    assert!(!memory.exists(&key).await.unwrap());
}

#[tokio::test]
async fn composite_resolves_env_and_vault_through_same_trait() {
    std::env::set_var("FORGE_SECRET_STORE_TEST_KEY", "from-env");
    let memory = MemorySecretStore::default();
    let key = credential_vault_ref("cred_env");
    memory
        .put(&key, SecretString::new("from-vault"))
        .await
        .unwrap();
    let store = CompositeSecretStore::new(EnvSecretStore::new(), memory);
    let env = store
        .resolve(&SecretRef::Env("FORGE_SECRET_STORE_TEST_KEY".into()))
        .await
        .unwrap();
    let vault = store.resolve(&key).await.unwrap();
    assert_eq!(env.reveal(), "from-env");
    assert_eq!(vault.reveal(), "from-vault");
    std::env::remove_var("FORGE_SECRET_STORE_TEST_KEY");
}

#[tokio::test]
async fn failed_put_leaves_previous_secret_intact() {
    let memory = MemorySecretStore::default();
    let key = credential_vault_ref("cred_keep");
    memory
        .put(&key, SecretString::new("old-value"))
        .await
        .unwrap();
    let failing = FailingPutStore {
        inner: memory.clone(),
    };
    let err = failing
        .put(&key, SecretString::new("new-value"))
        .await
        .expect_err("forced put failure");
    assert_eq!(err.code(), "SECRET_WRITE_FAILED");
    let kept = memory.resolve(&key).await.unwrap();
    assert_eq!(kept.reveal(), "old-value");
}

#[derive(Clone)]
struct FailingPutStore {
    inner: MemorySecretStore,
}

#[async_trait::async_trait]
impl SecretStore for FailingPutStore {
    async fn resolve(&self, reference: &SecretRef) -> Result<SecretString, SecretError> {
        self.inner.resolve(reference).await
    }

    async fn put(&self, _reference: &SecretRef, _value: SecretString) -> Result<(), SecretError> {
        Err(SecretError::write_failed("forced failure"))
    }

    async fn delete(&self, reference: &SecretRef) -> Result<(), SecretError> {
        self.inner.delete(reference).await
    }

    async fn exists(&self, reference: &SecretRef) -> Result<bool, SecretError> {
        self.inner.exists(reference).await
    }
}
