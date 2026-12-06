//! Per-owner storage quota accounting (Task 14).

use forge_module_storage::{FileRecord, FileStore, MemoryFileStore, StorageConfig, StorageState};
use std::path::PathBuf;
use std::sync::Arc;

use forge_contracts::storage::{
    ObjectKey, ObjectMetadata, ObjectStore, ObjectStoreError, ObjectStoreFuture, PutObject,
    SignDownloadRequest, SignUploadRequest, SignedDownload, SignedUpload,
};

#[derive(Default)]
struct NoopObjects;

impl ObjectStore for NoopObjects {
    fn put<'a>(&'a self, _object: PutObject) -> ObjectStoreFuture<'a, ObjectMetadata> {
        Box::pin(async { Err(ObjectStoreError::Invalid("unused".into())) })
    }

    fn get_bytes<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, Vec<u8>> {
        Box::pin(async move { Err(ObjectStoreError::NotFound(key.to_string())) })
    }

    fn head<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ObjectMetadata> {
        Box::pin(async move { Err(ObjectStoreError::NotFound(key.to_string())) })
    }

    fn delete<'a>(&'a self, _key: &'a ObjectKey) -> ObjectStoreFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn sign_upload<'a>(&'a self, _req: SignUploadRequest) -> ObjectStoreFuture<'a, SignedUpload> {
        Box::pin(async { Err(ObjectStoreError::Invalid("unused".into())) })
    }

    fn sign_download<'a>(
        &'a self,
        _req: SignDownloadRequest,
    ) -> ObjectStoreFuture<'a, SignedDownload> {
        Box::pin(async { Err(ObjectStoreError::Invalid("unused".into())) })
    }
}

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
            created_at_unix: 1,
        })
        .await
        .unwrap();
    assert_eq!(store.owner_usage_bytes("alice".into()).await.unwrap(), 10);
    assert_eq!(store.owner_usage_bytes("bob".into()).await.unwrap(), 50);
}

#[tokio::test]
async fn quota_config_is_honored_on_state() {
    let state = StorageState::new(
        StorageConfig {
            root: PathBuf::from("./unused"),
            max_bytes: 1024,
            allowed_exts: vec!["txt".into()],
            upload_intent_ttl_secs: 60,
            direct_upload: false,
            quota_bytes_per_owner: 100,
        },
        MemoryFileStore::shared(),
        Arc::new(NoopObjects),
    );
    assert_eq!(state.config().quota_bytes_per_owner, 100);
}
