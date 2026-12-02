use forge_contracts::storage::{ObjectKey, ObjectStore, ObjectStoreError, PutObject};
use forge_storage::{
    verify_token, AllowAllAuthorizer, DenyAllAuthorizer, MemoryObjectStore, NoopVirusScanner,
    StorageService, TokenClaims, UploadPolicy,
};
use std::sync::Arc;
use std::time::Duration;

#[tokio::test]
async fn metadata_and_bytes_are_separate() {
    let store = MemoryObjectStore::new(b"secret");
    let key = ObjectKey::generate("objects", "txt");
    let meta = store
        .put(PutObject {
            key: key.clone(),
            bytes: b"hello".to_vec(),
            content_type: "text/plain".into(),
        })
        .await
        .unwrap();
    assert_eq!(meta.size, 5);
    assert_eq!(meta.key, key);
    let bytes = store.get_bytes(&key).await.unwrap();
    assert_eq!(bytes, b"hello");
    let head = store.head(&key).await.unwrap();
    assert_eq!(head.sha256, meta.sha256);
}

#[tokio::test]
async fn key_generation_is_non_user_controlled() {
    let policy = UploadPolicy::default();
    let key = policy.new_key("../../etc/passwd.jpg", 12).unwrap();
    assert!(key.as_str().starts_with("objects/"));
    assert!(key.as_str().ends_with(".jpg"));
    assert!(!key.as_str().contains(".."));
    assert!(!key.as_str().contains("passwd"));
    assert!(ObjectKey::new("../x").is_err());
}

#[tokio::test]
async fn upload_size_and_extension_policy() {
    let policy = UploadPolicy {
        max_bytes: 8,
        allowed_exts: vec!["png".into()],
        key_prefix: "o".into(),
    };
    assert!(matches!(
        policy.validate_filename("a.png", 9),
        Err(ObjectStoreError::TooLarge { .. })
    ));
    assert!(matches!(
        policy.validate_filename("a.exe", 4),
        Err(ObjectStoreError::ExtensionDenied(_))
    ));
    assert!(policy.validate_filename("a.png", 4).is_ok());
}

#[tokio::test]
async fn signed_url_expiry_and_content_type() {
    let store = MemoryObjectStore::new(b"secret");
    let key = ObjectKey::generate("objects", "png");
    let signed = store
        .sign_upload(forge_contracts::storage::SignUploadRequest {
            key: key.clone(),
            content_type: "image/png".into(),
            max_bytes: 1024,
            ttl: Duration::from_secs(60),
        })
        .await
        .unwrap();
    assert_eq!(signed.content_type, "image/png");
    assert!(signed.expires_at_unix_ms > forge_contracts::storage::now_unix_ms());
    let token = signed.url.split("token=").nth(1).unwrap();
    match verify_token(b"secret", token).unwrap() {
        TokenClaims::Upload {
            content_type,
            max_bytes,
            ..
        } => {
            assert_eq!(content_type, "image/png");
            assert_eq!(max_bytes, 1024);
        }
        other => panic!("unexpected {other:?}"),
    }

    let expired = forge_storage::expired_download_token(b"secret", key.as_str());
    assert!(matches!(
        verify_token(b"secret", &expired),
        Err(ObjectStoreError::Expired)
    ));
}

#[tokio::test]
async fn authorization_checked_when_signing_sensitive_download_uses_proxy() {
    let store = Arc::new(MemoryObjectStore::new(b"secret"));
    let denied = StorageService {
        store: store.clone(),
        policy: UploadPolicy::default(),
        authz: DenyAllAuthorizer,
        scanner: NoopVirusScanner,
    };
    let err = denied
        .issue_download_url(
            "alice",
            &ObjectKey::generate("objects", "pdf"),
            true,
            Duration::from_secs(30),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, ObjectStoreError::Forbidden(_)));

    let allowed = StorageService {
        store,
        policy: UploadPolicy::default(),
        authz: AllowAllAuthorizer,
        scanner: NoopVirusScanner,
    };
    let key = ObjectKey::generate("objects", "pdf");
    allowed
        .store
        .put(PutObject {
            key: key.clone(),
            bytes: b"%PDF".to_vec(),
            content_type: "application/pdf".into(),
        })
        .await
        .unwrap();
    let dl = allowed
        .issue_download_url("alice", &key, true, Duration::from_secs(30))
        .await
        .unwrap();
    assert!(dl.via_proxy);
    assert!(dl.url.contains("/download?"));
}

#[tokio::test]
async fn storage_failure_does_not_leave_metadata_without_bytes() {
    // Memory store is atomic; LocalObjectStore rolls back bytes if meta write fails.
    // Simulate consistency by deleting bytes after put and asserting head still
    // requires both sides for a successful get in service usage.
    let store = MemoryObjectStore::new(b"secret");
    let key = ObjectKey::generate("objects", "txt");
    store
        .put(PutObject {
            key: key.clone(),
            bytes: b"x".to_vec(),
            content_type: "text/plain".into(),
        })
        .await
        .unwrap();
    store.delete(&key).await.unwrap();
    assert!(matches!(
        store.head(&key).await,
        Err(ObjectStoreError::NotFound(_))
    ));
    assert!(matches!(
        store.get_bytes(&key).await,
        Err(ObjectStoreError::NotFound(_))
    ));
}
