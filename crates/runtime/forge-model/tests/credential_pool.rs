use std::collections::BTreeMap;
use std::sync::Arc;

use forge_model::{
    CredentialContext, CredentialHealth, CredentialLimits, CredentialPool, ProviderCredential,
    SelectReason,
};
use forge_secret::{MemorySecretStore, SecretRef, SecretStore, SecretString};

async fn seed_secret(store: &MemorySecretStore, id: &str, value: &str) -> SecretRef {
    let reference = SecretRef::Vault(format!("ai/credential/{id}"));
    store
        .put(&reference, SecretString::new(value))
        .await
        .unwrap();
    reference
}

fn cred(
    id: &str,
    connection_id: &str,
    label: &str,
    secret_ref: SecretRef,
    priority: i32,
    weight: u32,
    enabled: bool,
) -> ProviderCredential {
    ProviderCredential {
        id: id.into(),
        connection_id: connection_id.into(),
        label: label.into(),
        secret_ref,
        priority,
        weight,
        enabled,
        limits: CredentialLimits::default(),
    }
}

#[tokio::test]
async fn prefers_higher_priority_and_filters_disabled() {
    let secrets = Arc::new(MemorySecretStore::default());
    let a = seed_secret(&secrets, "a", "sk-a").await;
    let b = seed_secret(&secrets, "b", "sk-b").await;
    let c = seed_secret(&secrets, "c", "sk-c").await;

    let pool = CredentialPool::new(secrets);
    pool.upsert(cred("a", "openai", "primary", a, 10, 1, true))
        .unwrap();
    pool.upsert(cred("b", "openai", "backup", b, 1, 1, true))
        .unwrap();
    pool.upsert(cred("c", "openai", "off", c, 100, 1, false))
        .unwrap();

    let selected = pool
        .select(&CredentialContext::new("openai", 1_000))
        .await
        .unwrap();
    assert_eq!(selected.lease.credential_id, "a");
    assert_eq!(selected.reason, SelectReason::Priority);
    assert_eq!(selected.lease.secret.reveal(), "sk-a");
}

#[tokio::test]
async fn stable_weighted_round_robin_within_priority() {
    let secrets = Arc::new(MemorySecretStore::default());
    let a = seed_secret(&secrets, "a", "sk-a").await;
    let b = seed_secret(&secrets, "b", "sk-b").await;

    let pool = CredentialPool::new(secrets);
    pool.upsert(cred("a", "openai", "a", a, 5, 2, true))
        .unwrap();
    pool.upsert(cred("b", "openai", "b", b, 5, 1, true))
        .unwrap();

    let mut counts = BTreeMap::<String, u32>::new();
    for _ in 0..30 {
        let selected = pool
            .select(&CredentialContext::new("openai", 1_000))
            .await
            .unwrap();
        assert_eq!(selected.reason, SelectReason::WeightedRoundRobin);
        *counts.entry(selected.lease.credential_id).or_default() += 1;
        pool.record_success("a");
        pool.record_success("b");
    }
    // weight 2:1 over 30 picks => 20:10
    assert_eq!(counts.get("a"), Some(&20));
    assert_eq!(counts.get("b"), Some(&10));
}

#[tokio::test]
async fn cooldown_filters_and_expires() {
    let secrets = Arc::new(MemorySecretStore::default());
    let a = seed_secret(&secrets, "a", "sk-a").await;
    let b = seed_secret(&secrets, "b", "sk-b").await;

    let pool = CredentialPool::new(secrets);
    pool.upsert(cred("a", "openai", "a", a, 10, 1, true))
        .unwrap();
    pool.upsert(cred("b", "openai", "b", b, 1, 1, true))
        .unwrap();

    pool.cool_down("a", 2_000, Some("AI_RATE_LIMITED"));
    assert!(matches!(
        pool.health("a", 1_500),
        Some(CredentialHealth::Cooling {
            until_unix_ms: 2_000
        })
    ));

    let selected = pool
        .select(&CredentialContext::new("openai", 1_500))
        .await
        .unwrap();
    assert_eq!(selected.lease.credential_id, "b");

    let selected = pool
        .select(&CredentialContext::new("openai", 2_001))
        .await
        .unwrap();
    assert_eq!(selected.lease.credential_id, "a");
}

#[tokio::test]
async fn same_deployment_retry_excludes_failed_key() {
    let secrets = Arc::new(MemorySecretStore::default());
    let a = seed_secret(&secrets, "a", "sk-a").await;
    let b = seed_secret(&secrets, "b", "sk-b").await;

    let pool = CredentialPool::new(secrets);
    pool.upsert(cred("a", "openai", "a", a, 10, 1, true))
        .unwrap();
    pool.upsert(cred("b", "openai", "b", b, 5, 1, true))
        .unwrap();

    let first = pool
        .select(&CredentialContext::new("openai", 1_000))
        .await
        .unwrap();
    assert_eq!(first.lease.credential_id, "a");
    pool.record_failure("a", "AI_PROVIDER_AUTH");

    let second = pool
        .select(&CredentialContext::new("openai", 1_000).excluding(["a"]))
        .await
        .unwrap();
    assert_eq!(second.lease.credential_id, "b");
}

#[tokio::test]
async fn sticky_selection_for_realtime_session() {
    let secrets = Arc::new(MemorySecretStore::default());
    let a = seed_secret(&secrets, "a", "sk-a").await;
    let b = seed_secret(&secrets, "b", "sk-b").await;

    let pool = CredentialPool::new(secrets);
    pool.upsert(cred("a", "openai", "a", a, 5, 1, true))
        .unwrap();
    pool.upsert(cred("b", "openai", "b", b, 5, 1, true))
        .unwrap();

    let first = pool
        .select(&CredentialContext::new("openai", 1_000).with_sticky("rt-session-1"))
        .await
        .unwrap();
    let first_id = first.lease.credential_id.clone();
    pool.record_success(&first_id);

    for _ in 0..5 {
        let again = pool
            .select(&CredentialContext::new("openai", 1_000).with_sticky("rt-session-1"))
            .await
            .unwrap();
        assert_eq!(again.reason, SelectReason::Sticky);
        assert_eq!(again.lease.credential_id, first_id);
        pool.record_success(&first_id);
    }
}

#[tokio::test]
async fn all_cooling_returns_stable_code() {
    let secrets = Arc::new(MemorySecretStore::default());
    let a = seed_secret(&secrets, "a", "sk-a").await;

    let pool = CredentialPool::new(secrets);
    pool.upsert(cred("a", "openai", "a", a, 1, 1, true))
        .unwrap();
    pool.cool_down("a", 9_999, Some("AI_RATE_LIMITED"));

    let err = pool
        .select(&CredentialContext::new("openai", 1_000))
        .await
        .unwrap_err();
    assert_eq!(err.code(), "AI_ALL_CREDENTIALS_COOLING");
}

#[tokio::test]
async fn duplicate_label_rejected() {
    let secrets = Arc::new(MemorySecretStore::default());
    let a = seed_secret(&secrets, "a", "sk-a").await;
    let b = seed_secret(&secrets, "b", "sk-b").await;
    let pool = CredentialPool::new(secrets);
    pool.upsert(cred("a", "openai", "main", a, 1, 1, true))
        .unwrap();
    let err = pool
        .upsert(cred("b", "openai", "main", b, 1, 1, true))
        .unwrap_err();
    assert_eq!(err.code(), "AI_INVALID_REQUEST");
}

#[tokio::test]
async fn health_tracks_credential_errors_not_request_errors() {
    let secrets = Arc::new(MemorySecretStore::default());
    let a = seed_secret(&secrets, "a", "sk-a").await;
    let pool = CredentialPool::new(secrets);
    pool.upsert(cred("a", "openai", "a", a, 1, 1, true))
        .unwrap();

    assert_eq!(pool.health("a", 1_000), Some(CredentialHealth::Healthy));
    pool.record_failure("a", "AI_INVALID_REQUEST");
    assert_eq!(pool.health("a", 1_000), Some(CredentialHealth::Healthy));
    pool.record_failure("a", "AI_PROVIDER_AUTH");
    assert_eq!(
        pool.health("a", 1_000),
        Some(CredentialHealth::Failed {
            code: "AI_PROVIDER_AUTH".into()
        })
    );
    pool.record_success("a");
    assert_eq!(pool.health("a", 1_000), Some(CredentialHealth::Healthy));
}
