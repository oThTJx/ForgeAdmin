//! Local API-proxy upload and backend identity coverage.

mod support;

use axum::Router;
use forge_admin_runtime::{MemoryAuditLog, SharedAudit};
use forge_auth::{
    shared_auth, AuthService, MemorySessionStore, MemoryUserDirectory, UserAccount, UserStatus,
};
use forge_contracts::storage::{ObjectKey, ObjectStore};
use forge_kernel::core::AttrMap;
use forge_module_storage::{
    MemoryFileStore, MemoryUploadPolicyStore, SharedStorage, StorageConfig, StorageState,
};
use forge_storage::{sign_upload_token, LocalObjectStore, ObjectStoreRegistry};
use futures_util::StreamExt;
use http::StatusCode;
use std::sync::Arc;
use support::{body_json, call, call_raw, storage_app};

struct Fixture {
    router: Router,
    metadata: Arc<MemoryFileStore>,
    objects: Arc<dyn ObjectStore>,
    session: String,
    provider: String,
    fingerprint: String,
}

async fn fixture() -> Fixture {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let service = AuthService::new(users.clone(), sessions);
    let password = service.hash_password("secret").unwrap();
    users
        .upsert(UserAccount {
            id: "alice".into(),
            username: "alice".into(),
            password,
            status: UserStatus::Active,
            permissions: vec![
                "storage.access".into(),
                "storage.upload".into(),
                "storage.delete".into(),
            ],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "en-US".into(),
        
            is_platform_admin: false,})
        .await
        .unwrap();
    let auth = shared_auth(service);
    let session = auth.login("alice", "secret").await.unwrap().session_id;

    let temp = tempfile::tempdir().expect("tempdir");
    let local = LocalObjectStore::new(temp.path().to_path_buf()).expect("local");
    let backend = local.backend_ref().clone();
    let objects: Arc<dyn ObjectStore> = Arc::new(local);
    let registry = Arc::new(ObjectStoreRegistry::single(
        backend.provider.clone(),
        backend.fingerprint.clone(),
        objects.clone(),
    ));
    let metadata = MemoryFileStore::shared();
    let storage: SharedStorage = Arc::new(StorageState::new(
        StorageConfig {
            absolute_max_upload_bytes: 64,
            absolute_max_image_pixels: 4_000_000,
        },
        metadata.clone(),
        Arc::new(MemoryUploadPolicyStore::seeded()),
        registry,
        b"upload-test-key".to_vec(),
    ));
    let audit: SharedAudit = MemoryAuditLog::shared();
    let router = storage_app(auth, storage, audit);
    Fixture {
        router,
        metadata,
        objects,
        session,
        provider: backend.provider,
        fingerprint: backend.fingerprint,
    }
}

async fn issue_local_upload(fixture: &Fixture) -> (String, String, String) {
    let response = call(
        &fixture.router,
        "POST",
        "/admin/files/upload-url",
        &fixture.session,
        serde_json::json!({
            "filename": "note.txt",
            "content_type": "text/plain",
            "expected_size": 5
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["delivery"], "api_proxy");
    (
        body["intent_id"].as_str().unwrap().to_string(),
        body["key"].as_str().unwrap().to_string(),
        body["url"].as_str().unwrap().to_string(),
    )
}

#[tokio::test]
async fn local_proxy_upload_streams_body_then_complete_succeeds() {
    let fixture = fixture().await;
    let (intent_id, key, url) = issue_local_upload(&fixture).await;
    let uploaded = call_raw(
        &fixture.router,
        "PUT",
        &url,
        "",
        b"hello".to_vec(),
        Some("text/plain"),
    )
    .await;
    assert_eq!(uploaded.status(), StatusCode::NO_CONTENT);

    let completed = call(
        &fixture.router,
        "POST",
        &format!("/admin/files/{intent_id}/complete"),
        &fixture.session,
        serde_json::Value::Null,
    )
    .await;
    assert_eq!(completed.status(), StatusCode::OK);
    let body = body_json(completed).await;
    assert_eq!(body["data"]["stored_name"], key);
    assert_eq!(body["data"]["storage_provider"], fixture.provider);
    assert_eq!(body["data"]["storage_fingerprint"], fixture.fingerprint);
    let record_id = body["data"]["id"].as_str().unwrap();
    assert!(fixture
        .metadata
        .get(record_id.into())
        .await
        .unwrap()
        .is_some());
}

#[tokio::test]
async fn local_proxy_rejects_expired_token() {
    let fixture = fixture().await;
    let (intent_id, key, _) = issue_local_upload(&fixture).await;
    let intent = fixture
        .metadata
        .get_upload_intent(intent_id.clone())
        .await
        .unwrap()
        .unwrap();
    let expired = sign_upload_token(
        b"upload-test-key",
        &intent_id,
        &key,
        "text/plain",
        5,
        &intent.policy.digest().unwrap(),
        1,
    );
    let response = call_raw(
        &fixture.router,
        "PUT",
        &format!("/files/upload?token={expired}"),
        "",
        b"hello".to_vec(),
        Some("text/plain"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(matches!(
        fixture.objects.head(&ObjectKey::new(key).unwrap()).await,
        Err(forge_contracts::storage::ObjectStoreError::NotFound(_))
    ));
}

#[tokio::test]
async fn local_proxy_rejects_second_successful_put_for_same_intent() {
    let fixture = fixture().await;
    let (_, key, url) = issue_local_upload(&fixture).await;
    let first = call_raw(
        &fixture.router,
        "PUT",
        &url,
        "",
        b"hello".to_vec(),
        Some("text/plain"),
    )
    .await;
    assert_eq!(first.status(), StatusCode::NO_CONTENT);

    let second = call_raw(
        &fixture.router,
        "PUT",
        &url,
        "",
        b"other".to_vec(),
        Some("text/plain"),
    )
    .await;
    assert_eq!(second.status(), StatusCode::CONFLICT);
    let stored = fixture
        .objects
        .open(&ObjectKey::new(key).unwrap())
        .await
        .unwrap();
    let bytes = axum::body::to_bytes(
        axum::body::Body::from_stream(
            stored
                .body
                .map(|chunk| chunk.map_err(std::io::Error::other)),
        ),
        usize::MAX,
    )
    .await
    .unwrap();
    assert_eq!(bytes.as_ref(), b"hello");
}

#[tokio::test]
async fn local_proxy_rejects_oversized_body_and_deletes_partial_object() {
    let fixture = fixture().await;
    let (intent_id, key, url) = issue_local_upload(&fixture).await;
    let response = call_raw(
        &fixture.router,
        "PUT",
        &url,
        "",
        b"too-big".to_vec(),
        Some("text/plain"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert!(fixture
        .metadata
        .get_upload_intent(intent_id)
        .await
        .unwrap()
        .is_some());
    assert!(matches!(
        fixture.objects.head(&ObjectKey::new(key).unwrap()).await,
        Err(forge_contracts::storage::ObjectStoreError::NotFound(_))
    ));
}

use forge_module_storage::*;
