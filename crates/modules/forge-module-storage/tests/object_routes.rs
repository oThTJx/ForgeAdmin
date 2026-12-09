//! ObjectStore-backed file route tests.

mod support;

use axum::Router;
use forge_admin_runtime::{MemoryAuditLog, SharedAudit};
use forge_auth::{
    shared_auth, AuthService, MemorySessionStore, MemoryUserDirectory, UserAccount, UserStatus,
};
use forge_contracts::storage::{
    ObjectByteStream, ObjectKey, ObjectMetadata, ObjectRead, ObjectStore, ObjectStoreError,
    ObjectStoreFuture, PutObject, SignUploadRequest, SignedUpload, UploadDelivery,
};
use forge_kernel::core::AttrMap;
use forge_module_storage::{
    FileRecord, FileStore, MemoryFileStore, SharedStorage, StorageConfig, StorageState,
};
use forge_storage::ObjectStoreRegistry;
use futures_util::StreamExt;
use http::StatusCode;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use support::{body_bytes, body_json, call, storage_app};

#[derive(Default)]
struct FakeObjectStore {
    objects: Mutex<HashMap<String, (ObjectMetadata, bytes::Bytes)>>,
    puts: Mutex<Vec<String>>,
    opens: Mutex<Vec<String>>,
    deletes: Mutex<Vec<String>>,
    fail_open: Mutex<bool>,
}

impl FakeObjectStore {
    fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    fn put_count(&self) -> usize {
        self.puts.lock().unwrap().len()
    }

    fn open_count(&self) -> usize {
        self.opens.lock().unwrap().len()
    }

    fn delete_count(&self) -> usize {
        self.deletes.lock().unwrap().len()
    }

    fn force_open_fail(&self, value: bool) {
        *self.fail_open.lock().unwrap() = value;
    }
}

impl ObjectStore for FakeObjectStore {
    fn put<'a>(&'a self, object: PutObject) -> ObjectStoreFuture<'a, ObjectMetadata> {
        Box::pin(async move {
            let metadata =
                ObjectMetadata::from_bytes(&object.key, object.bytes.as_ref(), object.content_type);
            self.puts
                .lock()
                .unwrap()
                .push(object.key.as_str().to_string());
            self.objects.lock().unwrap().insert(
                object.key.as_str().to_string(),
                (metadata.clone(), object.bytes),
            );
            Ok(metadata)
        })
    }

    fn put_stream<'a>(
        &'a self,
        key: ObjectKey,
        content_type: String,
        max_bytes: u64,
        mut body: ObjectByteStream,
    ) -> ObjectStoreFuture<'a, ObjectMetadata> {
        Box::pin(async move {
            let mut bytes = Vec::new();
            while let Some(chunk) = body.next().await {
                let chunk = chunk?;
                if bytes.len().saturating_add(chunk.len()) as u64 > max_bytes {
                    return Err(ObjectStoreError::TooLarge { max: max_bytes });
                }
                bytes.extend_from_slice(&chunk);
            }
            let bytes = bytes::Bytes::from(bytes);
            let metadata = ObjectMetadata::from_bytes(&key, bytes.as_ref(), content_type);
            self.puts.lock().unwrap().push(key.as_str().to_string());
            self.objects
                .lock()
                .unwrap()
                .insert(key.as_str().to_string(), (metadata.clone(), bytes));
            Ok(metadata)
        })
    }

    fn open<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ObjectRead> {
        Box::pin(async move {
            self.opens.lock().unwrap().push(key.as_str().to_string());
            if *self.fail_open.lock().unwrap() {
                return Err(ObjectStoreError::Backend("backend secret".into()));
            }
            let (metadata, bytes) = self
                .objects
                .lock()
                .unwrap()
                .get(key.as_str())
                .cloned()
                .ok_or_else(|| ObjectStoreError::NotFound(key.to_string()))?;
            Ok(ObjectRead {
                metadata,
                body: Box::pin(futures_util::stream::once(async move { Ok(bytes) })),
            })
        })
    }

    fn head<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ObjectMetadata> {
        Box::pin(async move {
            self.objects
                .lock()
                .unwrap()
                .get(key.as_str())
                .map(|(metadata, _)| metadata.clone())
                .ok_or_else(|| ObjectStoreError::NotFound(key.to_string()))
        })
    }

    fn delete<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ()> {
        Box::pin(async move {
            self.deletes.lock().unwrap().push(key.as_str().to_string());
            self.objects
                .lock()
                .unwrap()
                .remove(key.as_str())
                .map(|_| ())
                .ok_or_else(|| ObjectStoreError::NotFound(key.to_string()))
        })
    }

    fn sign_upload<'a>(&'a self, req: SignUploadRequest) -> ObjectStoreFuture<'a, SignedUpload> {
        Box::pin(async move {
            Ok(SignedUpload {
                key: req.key,
                delivery: UploadDelivery::Direct,
                url: "https://example.test/upload".into(),
                expires_at_unix_ms: 9_999_999_999,
                content_type: req.content_type,
                max_bytes: req.max_bytes,
                headers: Default::default(),
            })
        })
    }
}

struct Fixture {
    router: Router,
    objects: Arc<FakeObjectStore>,
    metadata: Arc<MemoryFileStore>,
    session: String,
    other_session: String,
}

async fn fixture() -> Fixture {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let service = AuthService::new(users.clone(), sessions);
    let password = service.hash_password("secret").unwrap();
    for (id, permissions) in [
        (
            "alice",
            vec![
                "storage.access".into(),
                "storage.upload".into(),
                "storage.delete".into(),
            ],
        ),
        (
            "bob",
            vec!["storage.access".into(), "storage.upload".into()],
        ),
    ] {
        users
            .upsert(UserAccount {
                id: id.into(),
                username: id.into(),
                password: password.clone(),
                status: UserStatus::Active,
                permissions,
                perm_version: 1,
                deleted: false,
                attrs: AttrMap::new(),
                allowed_entries: vec![],
                locale: "zh-CN".into(),
            })
            .await
            .unwrap();
    }
    let auth = shared_auth(service);
    let session = auth.login("alice", "secret").await.unwrap().session_id;
    let other_session = auth.login("bob", "secret").await.unwrap().session_id;

    let objects = FakeObjectStore::new();
    let metadata = MemoryFileStore::shared();
    let registry = Arc::new(ObjectStoreRegistry::single(
        "local",
        "local:test",
        objects.clone(),
    ));
    let storage: SharedStorage = Arc::new(StorageState::new(
        StorageConfig {
            max_bytes: 1024 * 1024,
            allowed_exts: vec!["png".into(), "txt".into()],
            upload_intent_ttl_secs: 900,
            quota_bytes_per_owner: 0,
        },
        metadata.clone(),
        registry,
        b"upload-test-key".to_vec(),
    ));
    let audit: SharedAudit = MemoryAuditLog::shared();
    let router = storage_app(auth, storage, audit);
    Fixture {
        router,
        objects,
        metadata,
        session,
        other_session,
    }
}

fn record(id: &str, key: &str, provider: &str, fingerprint: &str) -> FileRecord {
    FileRecord {
        id: id.into(),
        name: "a.png".into(),
        stored_name: key.into(),
        size: 7,
        content_type: Some("image/png".into()),
        sha256: forge_module_storage::sha256_hex(b"payload"),
        uploaded_by: Some("alice".into()),
        storage_provider: provider.into(),
        storage_fingerprint: fingerprint.into(),
        created_at_unix: 1,
    }
}

#[tokio::test]
async fn base64_upload_route_is_not_mounted() {
    let fixture = fixture().await;
    let response = call(
        &fixture.router,
        "POST",
        "/admin/files",
        &fixture.session,
        serde_json::json!({
            "filename": "a.png",
            "content_base64": "aGVsbG8="
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(fixture.objects.put_count(), 0);
}

#[tokio::test]
async fn upload_url_returns_direct_delivery_for_fake_store() {
    let fixture = fixture().await;
    let response = call(
        &fixture.router,
        "POST",
        "/admin/files/upload-url",
        &fixture.session,
        serde_json::json!({
            "filename": "a.png",
            "content_type": "image/png",
            "expected_size": 5
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = body_json(response).await;
    assert_eq!(value["delivery"], "direct");
    assert_eq!(value["url"], "https://example.test/upload");
}

#[tokio::test]
async fn download_streams_recorded_backend_after_authz() {
    let fixture = fixture().await;
    let key = "obj-1.png";
    let object_key = ObjectKey::new(key).unwrap();
    fixture
        .objects
        .put(PutObject {
            key: object_key.clone(),
            bytes: b"payload".to_vec().into(),
            content_type: "image/png".into(),
        })
        .await
        .unwrap();
    fixture
        .metadata
        .insert(record("f1", key, "local", "local:test"))
        .await
        .unwrap();

    let denied = call(
        &fixture.router,
        "GET",
        "/admin/files/f1/download",
        &fixture.other_session,
        Value::Null,
    )
    .await;
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);
    assert_eq!(fixture.objects.open_count(), 0);

    let ok = call(
        &fixture.router,
        "GET",
        "/admin/files/f1/download",
        &fixture.session,
        Value::Null,
    )
    .await;
    assert_eq!(ok.status(), StatusCode::OK);
    assert_eq!(fixture.objects.open_count(), 1);
    assert_eq!(body_bytes(ok).await, b"payload");
}

#[tokio::test]
async fn download_rejects_backend_fingerprint_mismatch() {
    let fixture = fixture().await;
    fixture
        .metadata
        .insert(record("f-mismatch", "missing.png", "local", "local:other"))
        .await
        .unwrap();
    let response = call(
        &fixture.router,
        "GET",
        "/admin/files/f-mismatch/download",
        &fixture.session,
        Value::Null,
    )
    .await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(fixture.objects.open_count(), 0);
}

#[tokio::test]
async fn delete_uses_recorded_backend_after_authz() {
    let fixture = fixture().await;
    let key = "del-1.png";
    fixture
        .objects
        .put(PutObject {
            key: ObjectKey::new(key).unwrap(),
            bytes: b"x".to_vec().into(),
            content_type: "image/png".into(),
        })
        .await
        .unwrap();
    fixture
        .metadata
        .insert(record("f-del", key, "local", "local:test"))
        .await
        .unwrap();

    let denied = call(
        &fixture.router,
        "DELETE",
        "/admin/files/f-del",
        &fixture.other_session,
        Value::Null,
    )
    .await;
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);
    assert_eq!(fixture.objects.delete_count(), 0);

    let ok = call(
        &fixture.router,
        "DELETE",
        "/admin/files/f-del",
        &fixture.session,
        Value::Null,
    )
    .await;
    assert_eq!(ok.status(), StatusCode::OK);
    assert_eq!(fixture.objects.delete_count(), 1);
}

#[tokio::test]
async fn backend_error_returns_500_without_backend_detail() {
    let fixture = fixture().await;
    fixture
        .metadata
        .insert(record("orphan", "missing.png", "local", "local:test"))
        .await
        .unwrap();
    fixture.objects.force_open_fail(true);

    let response = call(
        &fixture.router,
        "GET",
        "/admin/files/orphan/download",
        &fixture.session,
        Value::Null,
    )
    .await;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let body = String::from_utf8_lossy(&body_bytes(response).await).into_owned();
    assert!(!body.contains("missing.png"));
    assert!(!body.contains("backend secret"));
}
