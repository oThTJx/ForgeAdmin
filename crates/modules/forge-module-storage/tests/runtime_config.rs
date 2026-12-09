use std::sync::Arc;

use forge_module_storage::{MemoryFileStore, MemoryUploadPolicyStore, StorageConfig, StorageState};
use forge_storage::{MemoryObjectStore, ObjectStoreRegistry};

#[tokio::test]
async fn storage_state_exposes_policy_store_without_embedding_business_limits() {
    let metadata = MemoryFileStore::shared();
    let policies = Arc::new(MemoryUploadPolicyStore::seeded());
    let registry = Arc::new(ObjectStoreRegistry::single(
        "local",
        "local:test",
        Arc::new(MemoryObjectStore::new(b"object-test-key")),
    ));

    let storage = StorageState::new(
        StorageConfig {
            absolute_max_upload_bytes: 512 * 1024 * 1024,
            absolute_max_image_pixels: 64_000_000,
        },
        metadata,
        policies,
        registry,
        b"upload-test-key".to_vec(),
    );

    let boundary = storage.policy_store().get_boundary().await.unwrap();
    assert_eq!(boundary.max_file_bytes, 20 * 1024 * 1024);
    assert_eq!(
        storage.config().absolute_max_upload_bytes,
        512 * 1024 * 1024
    );
}
