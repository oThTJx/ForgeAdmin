//! Per-owner storage quota accounting.

use forge_module_storage::{FileRecord, FileStore, MemoryFileStore, StorageConfig, StorageState};
use forge_storage::{MemoryObjectStore, ObjectStoreRegistry};
use std::sync::Arc;

#[tokio::test]
async fn owner_usage_counts_only_own_files() {
    let store = MemoryFileStore::new();
    store
        .insert(FileRecord {
            id: "1".into(),
            name: "a.txt".into(),
            stored_name: "a.txt".into(),
            size: 10,
            content_type: None,
            sha256: "x".into(),
            uploaded_by: Some("alice".into()),
            storage_provider: "local".into(),
            storage_fingerprint: "local:test".into(),
            created_at_unix: 1,
        })
        .await
        .unwrap();
    store
        .insert(FileRecord {
            id: "2".into(),
            name: "b.txt".into(),
            stored_name: "b.txt".into(),
            size: 50,
            content_type: None,
            sha256: "y".into(),
            uploaded_by: Some("bob".into()),
            storage_provider: "local".into(),
            storage_fingerprint: "local:test".into(),
            created_at_unix: 1,
        })
        .await
        .unwrap();
    assert_eq!(store.owner_usage_bytes("alice".into()).await.unwrap(), 10);
    assert_eq!(store.owner_usage_bytes("bob".into()).await.unwrap(), 50);
}

#[tokio::test]
async fn quota_config_is_honored_on_state() {
    let objects = Arc::new(MemoryObjectStore::new(b"test"));
    let registry = Arc::new(ObjectStoreRegistry::single("local", "local:test", objects));
    let state = StorageState::new(
        StorageConfig {
            max_bytes: 1024,
            allowed_exts: vec!["txt".into()],
            upload_intent_ttl_secs: 60,
            quota_bytes_per_owner: 100,
        },
        MemoryFileStore::shared(),
        registry,
        b"upload-test-key".to_vec(),
    );
    assert_eq!(state.config().quota_bytes_per_owner, 100);
}
