use bytes::Bytes;
use forge_contracts::storage::{
    ObjectBackendRef, ObjectKey, ObjectMetadata, ObjectStore, ObjectStoreError, PutObject,
};
use forge_storage::{
    map_opendal_error, sign_upload_token, verify_upload_token, LocalObjectStore, MemoryObjectStore,
    ObjectStoreRegistry, TokenClaims,
};
use futures_util::{stream, StreamExt};
use std::sync::Arc;
use std::time::Duration;

fn stream_bytes(chunks: Vec<&'static [u8]>) -> forge_contracts::storage::ObjectByteStream {
    Box::pin(stream::iter(
        chunks
            .into_iter()
            .map(|chunk| Ok(Bytes::from_static(chunk))),
    ))
}

async fn collect(body: forge_contracts::storage::ObjectByteStream) -> Vec<u8> {
    body.collect::<Vec<_>>()
        .await
        .into_iter()
        .map(|chunk| chunk.expect("stream chunk"))
        .flatten()
        .collect()
}

#[tokio::test]
async fn local_put_open_round_trip_streams_bytes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalObjectStore::new(dir.path().to_path_buf()).expect("local store");
    let key = ObjectKey::generate("objects", "txt");

    store
        .put(PutObject {
            key: key.clone(),
            bytes: Bytes::from_static(b"hello-local"),
            content_type: "text/plain".into(),
        })
        .await
        .expect("put");

    let head = store.head(&key).await.expect("head");
    assert_eq!(head.size, 11);
    assert_eq!(head.content_type, "text/plain");

    let read = store.open(&key).await.expect("open");
    assert_eq!(collect(read.body).await, b"hello-local");
}

#[test]
fn local_backend_fingerprint_is_opaque_and_stable() {
    let dir = tempfile::tempdir().expect("tempdir");
    let first = LocalObjectStore::new(dir.path().to_path_buf()).expect("first");
    let second = LocalObjectStore::new(dir.path().to_path_buf()).expect("second");
    let first_fingerprint = first.backend_ref().fingerprint.clone();
    assert_eq!(first_fingerprint, second.backend_ref().fingerprint);
    assert!(!first_fingerprint.contains(&*dir.path().to_string_lossy()));
    assert!(first_fingerprint.starts_with("local:"));
}

#[tokio::test]
async fn local_put_stream_rejects_oversized_body() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalObjectStore::new(dir.path().to_path_buf()).expect("local store");
    let key = ObjectKey::generate("objects", "bin");
    let err = store
        .put_stream(
            key.clone(),
            "application/octet-stream".into(),
            64,
            stream_bytes(vec![&[0u8; 40][..], &[0u8; 25][..]]),
        )
        .await
        .expect_err("oversized stream");
    assert!(matches!(err, ObjectStoreError::TooLarge { max: 64 }));
    assert!(matches!(
        store.head(&key).await,
        Err(ObjectStoreError::NotFound(_))
    ));
}

#[tokio::test]
async fn registry_resolves_recorded_backend_only() {
    let registry = ObjectStoreRegistry::new();
    let local = Arc::new(MemoryObjectStore::new(b"local"));
    let s3 = Arc::new(MemoryObjectStore::new(b"s3"));
    let local_ref = ObjectBackendRef {
        provider: "local".into(),
        fingerprint: "local:one".into(),
    };
    let s3_ref = ObjectBackendRef {
        provider: "s3".into(),
        fingerprint: "s3:two".into(),
    };

    registry.register(local_ref.clone(), local);
    registry.register(s3_ref, s3.clone());
    registry.activate(local_ref.clone()).expect("activate");

    let resolved = registry.resolve(&local_ref).expect("local backend");
    let key = ObjectKey::generate("objects", "txt");
    resolved
        .put(PutObject {
            key: key.clone(),
            bytes: Bytes::from_static(b"local"),
            content_type: "text/plain".into(),
        })
        .await
        .expect("put local");
    assert!(matches!(
        s3.head(&key).await,
        Err(ObjectStoreError::NotFound(_))
    ));
    assert!(matches!(
        registry.resolve(&ObjectBackendRef {
            provider: "local".into(),
            fingerprint: "s3:two".into()
        }),
        Err(ObjectStoreError::Unavailable(_))
    ));
}

#[tokio::test]
async fn registry_reports_missing_backend_as_unavailable() {
    let registry = ObjectStoreRegistry::new();
    let facade = registry.facade();
    let err = facade
        .head(&ObjectKey::generate("objects", "txt"))
        .await
        .expect_err("no active backend");
    assert!(matches!(err, ObjectStoreError::Unavailable(_)));

    let err = match registry.resolve(&ObjectBackendRef {
        provider: "s3".into(),
        fingerprint: "missing".into(),
    }) {
        Ok(_) => panic!("missing backend resolved"),
        Err(error) => error,
    };
    assert!(matches!(err, ObjectStoreError::Unavailable(_)));
}

#[tokio::test]
async fn local_upload_token_binds_intent_key_type_size_and_expiry() {
    let token = sign_upload_token(
        b"secret",
        "intent-1",
        "uploads/a.png",
        "image/png",
        12,
        "policy-digest",
        4_000_000_000_000,
    );
    let claims = verify_upload_token(b"secret", &token).expect("token");
    assert_eq!(
        claims,
        TokenClaims {
            intent_id: "intent-1".into(),
            object_key: "uploads/a.png".into(),
            content_type: "image/png".into(),
            max_bytes: 12,
            policy_digest: "policy-digest".into(),
            expires_at_unix_ms: 4_000_000_000_000,
        }
    );

    let different = sign_upload_token(
        b"secret",
        "intent-2",
        "uploads/b.png",
        "image/jpeg",
        13,
        "other-policy-digest",
        4_000_000_000_001,
    );
    assert_ne!(token, different);
    assert!(matches!(
        verify_upload_token(
            b"secret",
            &sign_upload_token(
                b"secret",
                "expired",
                "x",
                "text/plain",
                1,
                "policy-digest",
                1
            )
        ),
        Err(ObjectStoreError::Expired)
    ));
}

#[test]
fn opendal_permission_denied_maps_to_forbidden() {
    let error = opendal::Error::new(
        opendal::ErrorKind::PermissionDenied,
        "access denied by backend",
    );
    assert!(matches!(
        map_opendal_error(error),
        ObjectStoreError::Forbidden(_)
    ));
    assert!(!matches!(
        map_opendal_error(opendal::Error::new(
            opendal::ErrorKind::RateLimited,
            "slow down"
        )),
        ObjectStoreError::NotFound(_)
    ));
}

#[test]
fn upload_metadata_constructor_is_contract_owned() {
    let key = ObjectKey::generate("objects", "txt");
    let metadata = ObjectMetadata::from_bytes(&key, b"abc", "text/plain");
    assert_eq!(metadata.size, 3);
    assert_eq!(metadata.content_type, "text/plain");
    assert!(!metadata.sha256.is_empty());
}

#[tokio::test]
async fn empty_stream_is_rejected_without_leaving_an_object() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalObjectStore::new(dir.path().to_path_buf()).expect("local store");
    let key = ObjectKey::generate("objects", "bin");
    let err = store
        .put_stream(
            key.clone(),
            "application/octet-stream".into(),
            64,
            stream_bytes(vec![]),
        )
        .await
        .expect_err("empty stream");
    assert!(matches!(err, ObjectStoreError::Invalid(_)));
    assert!(matches!(
        store.head(&key).await,
        Err(ObjectStoreError::NotFound(_))
    ));
}

#[tokio::test]
async fn stream_error_removes_partial_object() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalObjectStore::new(dir.path().to_path_buf()).expect("local store");
    let key = ObjectKey::generate("objects", "bin");
    let body = Box::pin(stream::iter(vec![
        Ok(Bytes::from_static(b"partial")),
        Err(ObjectStoreError::Invalid("stream failed".into())),
    ]));
    let err = store
        .put_stream(key.clone(), "application/octet-stream".into(), 64, body)
        .await
        .expect_err("stream error");
    assert!(matches!(err, ObjectStoreError::Invalid(_)));
    assert!(matches!(
        store.head(&key).await,
        Err(ObjectStoreError::NotFound(_))
    ));
}

#[tokio::test]
async fn memory_object_store_rejects_presign_by_default() {
    let store = MemoryObjectStore::new(b"k");
    let err = store
        .presign_put(
            &ObjectKey::new("a.png").unwrap(),
            "image/png",
            Duration::from_secs(60),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, ObjectStoreError::Unsupported(_)));
}

#[tokio::test]
async fn memory_object_store_reads_a_byte_range() {
    let store = MemoryObjectStore::new(b"k");
    let key = ObjectKey::new("a.bin").unwrap();
    store
        .put(PutObject {
            key: key.clone(),
            bytes: Bytes::from_static(b"0123456789"),
            content_type: "application/octet-stream".into(),
        })
        .await
        .unwrap();
    let mut read = store.open_range(&key, 2, 4).await.unwrap();
    assert_eq!(read.metadata.size, 3);
    let mut out = Vec::new();
    while let Some(chunk) = read.body.next().await {
        out.extend_from_slice(&chunk.unwrap());
    }
    assert_eq!(out, b"234");
}

#[tokio::test]
async fn local_object_store_reads_a_byte_range() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalObjectStore::new(dir.path().to_path_buf()).expect("local store");
    let key = ObjectKey::new("range.bin").unwrap();
    store
        .put(PutObject {
            key: key.clone(),
            bytes: Bytes::from_static(b"0123456789"),
            content_type: "application/octet-stream".into(),
        })
        .await
        .unwrap();
    let mut read = store.open_range(&key, 2, 4).await.unwrap();
    assert_eq!(read.metadata.size, 3);
    assert_eq!(read.metadata.content_type, "application/octet-stream");
    let mut out = Vec::new();
    while let Some(chunk) = read.body.next().await {
        out.extend_from_slice(&chunk.unwrap());
    }
    assert_eq!(out, b"234");
}
