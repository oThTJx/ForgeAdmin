//! Per-owner storage quota accounting.

use forge_module_storage::{
    resolve_upload_policy, seeded_upload_boundary, seeded_upload_policies, CompleteOutcome,
    EffectiveUploadPolicy, FileRecord, MemoryFileStore, MemoryUploadPolicyStore,
    StorageConfig, StorageState, UploadDelivery, UploadIntentPhase,
};
use forge_storage::{MemoryObjectStore, ObjectStoreRegistry};
use std::sync::Arc;

fn sample_policy() -> EffectiveUploadPolicy {
    let boundary = seeded_upload_boundary();
    let policy = seeded_upload_policies()
        .into_iter()
        .find(|policy| policy.key == "default")
        .unwrap();
    resolve_upload_policy(&boundary, &policy).unwrap()
}

fn record(id: &str, owner: &str, size: u64) -> FileRecord {
    FileRecord {
        id: id.into(),
        name: format!("{id}.txt"),
        stored_name: format!("{id}.txt"),
        size,
        content_type: Some("text/plain".into()),
        sha256: id.into(),
        uploaded_by: Some(owner.into()),
        storage_provider: "local".into(),
        storage_fingerprint: "local:test".into(),
        created_at_unix: 1,
        format: Some(forge_module_storage::FileFormat::Txt),
        policy_key: Some("default".into()),
        policy_revision: Some(1),
        image_width: None,
        image_height: None,
        image_pixels: None,
        data_scope: forge_module_storage::FileDataScope::Tenant,
        tenant_id: "default".into(),
        deleted_at_unix: None,
    }
}

#[tokio::test]
async fn owner_usage_counts_only_own_files() {
    let store = MemoryFileStore::new();
    store.insert(record("1", "alice", 10)).await.unwrap();
    store.insert(record("2", "bob", 50)).await.unwrap();
    assert_eq!(
        store
            .owner_usage_bytes(Some("default".into()), "alice".into())
            .await
            .unwrap(),
        10
    );
    assert_eq!(
        store
            .owner_usage_bytes(Some("default".into()), "bob".into())
            .await
            .unwrap(),
        50
    );
}

#[tokio::test]
async fn quota_config_is_honored_on_state() {
    let objects = Arc::new(MemoryObjectStore::new(b"test"));
    let registry = Arc::new(ObjectStoreRegistry::single("local", "local:test", objects));
    let state = StorageState::new(
        StorageConfig {
            absolute_max_upload_bytes: 1024,
            absolute_max_image_pixels: 4_000_000,
        },
        MemoryFileStore::shared(),
        Arc::new(
            MemoryUploadPolicyStore::new(
                forge_module_storage::UploadBoundary {
                    quota_bytes_per_owner: 100,
                    upload_intent_ttl_secs: 60,
                    ..seeded_upload_boundary()
                },
                seeded_upload_policies(),
            )
            .expect("policy store"),
        ),
        registry,
        b"upload-test-key".to_vec(),
    );
    assert_eq!(
        state
            .policy_store()
            .get_boundary()
            .await
            .unwrap()
            .quota_bytes_per_owner,
        100
    );
}

#[tokio::test]
async fn completion_rejects_quota_overrun_atomically() {
    let store = MemoryFileStore::new();
    store.insert(record("first", "alice", 10)).await.unwrap();
    let intent = forge_module_storage::FileUploadIntent {
        id: "intent".into(),
        object_key: "b.txt".into(),
        filename: "b.txt".into(),
        content_type: "text/plain".into(),
        expected_size: 10,
        expected_sha256: None,
        uploaded_by: "alice".into(),
        data_scope: forge_module_storage::FileDataScope::Tenant,
        tenant_id: "default".into(),
        delivery: UploadDelivery::ApiProxy,
        file_id: None,
        storage_provider: "local".into(),
        storage_fingerprint: "local:test".into(),
        expires_at_unix: 100,
        completed_at_unix: None,
        cleanup_attempted_at_unix: None,
        cleanup_error: None,
        policy: sample_policy(),
        phase: UploadIntentPhase::Uploaded,
        upload_lease_until_unix: None,
        uploaded_at_unix: Some(1),
    };
    store.create_upload_intent(intent).await.unwrap();
    let second = record("second", "alice", 10);
    let outcome = store
        .complete_upload_intent("intent".into(), second, 15)
        .await
        .expect("quota overrun is a business outcome");
    assert!(matches!(outcome, CompleteOutcome::QuotaExceeded { .. }));
    assert!(store.get("second".into()).await.unwrap().is_none());
}

use forge_module_storage::*;
