//! Tenant-scoped artifacts (Plan 5 Task 4).

use forge_contracts::storage::{ObjectBackendRef, ObjectKey, ObjectStore};
use forge_run::{
    artifact_object_key, ArtifactError, Citation, NewArtifact, RunArtifactStore, RunId,
};
use forge_storage::{MemoryObjectStore, ObjectStoreRegistry};
use futures_util::StreamExt;

#[tokio::test]
async fn tenants_are_isolated_and_citations_carry_path_version() {
    let store = RunArtifactStore::new();
    let run_a = RunId("run-a".into());
    let run_b = RunId("run-b".into());

    let a = store
        .put(
            "tenant-a",
            &run_a,
            NewArtifact {
                name: "draft".into(),
                kind: "report".into(),
                bytes: b"secret-a".to_vec(),
                citations: vec![Citation {
                    path: "docs/kb/faq-public.md".into(),
                    version: "abc123".into(),
                }],
            },
        )
        .await
        .unwrap();
    let b = store
        .put(
            "tenant-b",
            &run_b,
            NewArtifact {
                name: "draft".into(),
                kind: "report".into(),
                bytes: b"secret-b".to_vec(),
                citations: vec![],
            },
        )
        .await
        .unwrap();

    assert!(a.key.starts_with("run/tenant-a/run-a/"));
    assert!(b.key.starts_with("run/tenant-b/run-b/"));
    assert_ne!(a.key, b.key);
    assert_eq!(a.citations[0].path, "docs/kb/faq-public.md");
    assert_eq!(a.citations[0].version, "abc123");

    let (bytes, meta) = store.get_bytes("tenant-a", &a.key).await.unwrap();
    assert_eq!(bytes, b"secret-a");
    assert_eq!(meta.reference.name, "draft");

    let err = store.get_bytes("tenant-b", &a.key).await.unwrap_err();
    assert_eq!(err, ArtifactError::Forbidden);

    let expected = artifact_object_key("tenant-a", "run-a", &a.reference.id, 1).unwrap();
    assert_eq!(a.key, expected);
    assert!(matches!(
        artifact_object_key("bad/tenant", "run-a", &a.reference.id, 1),
        Err(ArtifactError::Invalid(_))
    ));
}

#[tokio::test]
async fn artifact_store_uses_injected_object_store() {
    let objects = std::sync::Arc::new(MemoryObjectStore::new(b"injected-key"));
    let backend = ObjectBackendRef {
        provider: "memory".into(),
        fingerprint: "memory:test".into(),
    };
    let registry = std::sync::Arc::new(ObjectStoreRegistry::single(
        backend.provider.clone(),
        backend.fingerprint.clone(),
        objects.clone(),
    ));
    let store = RunArtifactStore::with_registry(registry);
    let run = RunId("run-injected".into());
    let stored = store
        .put(
            "tenant-a",
            &run,
            NewArtifact {
                name: "report".into(),
                kind: "case.report".into(),
                bytes: b"durable bytes".to_vec(),
                citations: vec![],
            },
        )
        .await
        .expect("put");
    let key = ObjectKey::new(stored.key.clone()).expect("key");
    let mut read = objects.open(&key).await.expect("object");
    let mut bytes = Vec::new();
    while let Some(chunk) = read.body.next().await {
        bytes.extend_from_slice(&chunk.expect("chunk"));
    }
    assert_eq!(bytes, b"durable bytes");
}

#[tokio::test]
async fn artifact_read_survives_backend_switch() {
    let first = std::sync::Arc::new(MemoryObjectStore::new(b"first"));
    let second = std::sync::Arc::new(MemoryObjectStore::new(b"second"));
    let first_ref = ObjectBackendRef {
        provider: "local".into(),
        fingerprint: "local:one".into(),
    };
    let second_ref = ObjectBackendRef {
        provider: "s3".into(),
        fingerprint: "s3:two".into(),
    };
    let registry = std::sync::Arc::new(ObjectStoreRegistry::new());
    registry.register(first_ref.clone(), first);
    registry.register(second_ref.clone(), second.clone());
    registry.activate(first_ref).unwrap();

    let store = RunArtifactStore::with_registry(registry.clone());
    let run = RunId("run-switch".into());
    let stored = store
        .put(
            "tenant-a",
            &run,
            NewArtifact {
                name: "report".into(),
                kind: "case.report".into(),
                bytes: b"first backend".to_vec(),
                citations: vec![],
            },
        )
        .await
        .expect("put");

    registry.activate(second_ref).unwrap();
    assert!(matches!(
        second
            .open(&ObjectKey::new(stored.key.clone()).unwrap())
            .await,
        Err(forge_contracts::storage::ObjectStoreError::NotFound(_))
    ));
    let (bytes, _) = store.get_bytes("tenant-a", &stored.key).await.unwrap();
    assert_eq!(bytes, b"first backend");
}
