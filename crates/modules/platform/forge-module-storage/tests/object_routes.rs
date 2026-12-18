//! ObjectStore-backed file route tests.

mod support;

use axum::Router;
use forge_admin_runtime::{MemoryAuditLog, SharedAudit};
use forge_auth::{
    shared_auth, AuthService, MemorySessionStore, MemoryUserDirectory, SessionStore, TenantBinding,
    UserAccount, UserStatus,
};
use forge_contracts::storage::{
    ObjectByteStream, ObjectKey, ObjectMetadata, ObjectRead, ObjectStore, ObjectStoreError,
    ObjectStoreFuture, PutObject,
};
use forge_kernel::core::AttrMap;
use forge_module_storage::{
    FileRecord, MemoryFileStore, MemoryUploadPolicyStore, SharedStorage, StorageConfig,
    StorageState,
};
use forge_storage::{MemoryObjectStore, ObjectStoreRegistry};
use futures_util::StreamExt;
use http::StatusCode;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use support::{
    body_bytes, body_json, call, call_with_headers, storage_app, storage_app_with_tenant,
};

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
            
                is_super_admin: false,})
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
            absolute_max_upload_bytes: 1024 * 1024,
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
        objects,
        metadata,
        session,
        other_session,
    }
}

fn record(id: &str, key: &str, provider: &str, fingerprint: &str) -> FileRecord {
    record_in("default", id, key, provider, fingerprint)
}

fn record_deployment(id: &str, key: &str, provider: &str, fingerprint: &str) -> FileRecord {
    let mut row = record_in("", id, key, provider, fingerprint);
    row.data_scope = forge_module_storage::FileDataScope::Deployment;
    row.tenant_id = String::new();
    row
}

fn record_in(tenant: &str, id: &str, key: &str, provider: &str, fingerprint: &str) -> FileRecord {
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
        format: Some(forge_module_storage::FileFormat::Png),
        policy_key: Some("default".into()),
        policy_revision: Some(1),
        image_width: Some(1),
        image_height: Some(1),
        image_pixels: Some(1),
        data_scope: forge_module_storage::FileDataScope::Tenant,
        tenant_id: tenant.into(),
        deleted_at_unix: None,
    }
}

async fn rebind_session_global(sessions: &MemorySessionStore, session_id: &str) {
    let mut record = sessions.get(session_id).await.unwrap().unwrap();
    record.tenant = TenantBinding::Global;
    // Re-derive the shell after the rebind: `create` validates scope against the
    // binding, so a stale `tenant_base` scope would be rejected.
    let record = record.with_inferred_shell().unwrap();
    sessions.create(record).await.unwrap();
}

async fn put_object(objects: &FakeObjectStore, key: &str, bytes: &[u8], content_type: &str) {
    objects
        .put(PutObject {
            key: ObjectKey::new(key).unwrap(),
            bytes: bytes.to_vec().into(),
            content_type: content_type.into(),
        })
        .await
        .unwrap();
}

async fn tenant_fixture() -> Fixture {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let service = AuthService::new(users.clone(), sessions.clone());
    let password = service.hash_password("secret").unwrap();
    let mut alice_attrs = AttrMap::new();
    alice_attrs.insert("tenant", "tenant-a");
    let mut bob_attrs = AttrMap::new();
    bob_attrs.insert("tenant", "tenant-b");
    users
        .upsert(UserAccount {
            id: "alice".into(),
            username: "alice".into(),
            password: password.clone(),
            status: UserStatus::Active,
            permissions: vec![
                "storage.access".into(),
                "storage.access.all".into(),
                "storage.upload".into(),
                "storage.delete".into(),
            ],
            perm_version: 1,
            deleted: false,
            attrs: alice_attrs,
            allowed_entries: vec![],
            locale: "zh-CN".into(),
            is_super_admin: false,
        })
        .await
        .unwrap();
    users
        .upsert(UserAccount {
            id: "bob".into(),
            username: "bob".into(),
            password: password.clone(),
            status: UserStatus::Active,
            permissions: vec!["storage.access".into(), "storage.upload".into()],
            perm_version: 1,
            deleted: false,
            attrs: bob_attrs,
            allowed_entries: vec![],
            locale: "zh-CN".into(),
            is_super_admin: false,
        })
        .await
        .unwrap();
    let auth = shared_auth(service);
    let session = auth.login("alice", "secret").await.unwrap().session_id;
    let other_session = auth.login("bob", "secret").await.unwrap().session_id;
    let mut alice_session = sessions.get(&session).await.unwrap().unwrap();
    alice_session.tenant = TenantBinding::tenant("tenant-a");
    sessions.create(alice_session).await.unwrap();
    let mut bob_session = sessions.get(&other_session).await.unwrap().unwrap();
    bob_session.tenant = TenantBinding::tenant("tenant-b");
    sessions.create(bob_session).await.unwrap();
    let objects = FakeObjectStore::new();
    let metadata = MemoryFileStore::shared();
    let registry = Arc::new(ObjectStoreRegistry::single(
        "local",
        "local:test",
        objects.clone(),
    ));
    let storage: SharedStorage = Arc::new(StorageState::new(
        StorageConfig {
            absolute_max_upload_bytes: 1024 * 1024,
            absolute_max_image_pixels: 4_000_000,
        },
        metadata.clone(),
        Arc::new(MemoryUploadPolicyStore::seeded()),
        registry,
        b"upload-test-key".to_vec(),
    ));
    let audit: SharedAudit = MemoryAuditLog::shared();
    let router = storage_app_with_tenant(auth, storage, audit, true);
    Fixture {
        router,
        objects,
        metadata,
        session,
        other_session,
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
async fn upload_url_uses_size_bounded_api_proxy_for_storage_backend() {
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
    assert_eq!(value["delivery"], "api_proxy");
    assert!(value["url"]
        .as_str()
        .unwrap()
        .starts_with("/files/upload?token="));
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
    put_object(&fixture.objects, key, b"x", "image/png").await;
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
    assert_eq!(fixture.objects.delete_count(), 0);
    let row = fixture.metadata.get("f-del".into()).await.unwrap().unwrap();
    assert!(row.deleted_at_unix.is_some());
}

#[tokio::test]
async fn access_all_does_not_cross_tenants() {
    let fx = tenant_fixture().await;
    fx.metadata
        .insert(record_in(
            "tenant-a",
            "f-a",
            "uploads/f-a.png",
            "local",
            "local:test",
        ))
        .await
        .unwrap();
    fx.metadata
        .insert(record_in(
            "tenant-b",
            "f-b",
            "uploads/f-b.png",
            "local",
            "local:test",
        ))
        .await
        .unwrap();
    let list =
        body_json(call(&fx.router, "GET", "/admin/files", &fx.session, Value::Null).await).await;
    assert_eq!(list["total"], 1);
    assert_eq!(list["data"][0]["id"], "f-a");
    let denied = call(
        &fx.router,
        "GET",
        "/admin/files/f-b/download",
        &fx.session,
        Value::Null,
    )
    .await;
    assert_eq!(denied.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn delete_is_soft_and_hides_the_file() {
    let fx = fixture().await;
    put_object(&fx.objects, "uploads/f1.png", b"payload", "image/png").await;
    fx.metadata
        .insert(record("f1", "uploads/f1.png", "local", "local:test"))
        .await
        .unwrap();
    let deleted = call(
        &fx.router,
        "DELETE",
        "/admin/files/f1",
        &fx.session,
        Value::Null,
    )
    .await;
    assert_eq!(deleted.status(), StatusCode::OK);
    let row = fx.metadata.get("f1".into()).await.unwrap().unwrap();
    assert!(row.deleted_at_unix.is_some());
    assert_eq!(
        fx.objects.delete_count(),
        0,
        "soft delete must not touch the object"
    );
    let download = call(
        &fx.router,
        "GET",
        "/admin/files/f1/download",
        &fx.session,
        Value::Null,
    )
    .await;
    assert_eq!(download.status(), StatusCode::NOT_FOUND);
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

fn encode_png(width: u32, height: u32) -> Vec<u8> {
    use image::{DynamicImage, ImageFormat};
    use std::io::Cursor;
    let mut output = Cursor::new(Vec::new());
    DynamicImage::new_rgba8(width, height)
        .write_to(&mut output, ImageFormat::Png)
        .unwrap();
    output.into_inner()
}

async fn mark_uploaded(fixture: &Fixture, intent_id: &str) {
    let now = forge_auth::unix_now();
    fixture
        .metadata
        .claim_upload_intent(intent_id.to_string(), now, now + 300)
        .await
        .unwrap();
    fixture
        .metadata
        .mark_upload_intent_uploaded(intent_id.to_string(), now)
        .await
        .unwrap();
}

#[tokio::test]
async fn renamed_image_is_deleted_and_never_enters_file_catalog() {
    let fixture = fixture().await;
    let png = encode_png(2, 2);
    let response = call(
        &fixture.router,
        "POST",
        "/admin/files/upload-url",
        &fixture.session,
        serde_json::json!({
            "filename": "avatar.jpg",
            "content_type": "image/jpeg",
            "expected_size": png.len()
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = body_json(response).await;
    let intent_id = value["intent_id"].as_str().unwrap().to_string();
    let object_key = value["key"].as_str().unwrap().to_string();
    fixture
        .objects
        .put(PutObject {
            key: ObjectKey::new(object_key.clone()).unwrap(),
            bytes: png.into(),
            content_type: "image/jpeg".into(),
        })
        .await
        .unwrap();
    mark_uploaded(&fixture, &intent_id).await;
    let response = call(
        &fixture.router,
        "POST",
        &format!("/admin/files/{intent_id}/complete"),
        &fixture.session,
        Value::Null,
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        fixture
            .metadata
            .list(forge_module_storage::FileListQuery {
                data_scope: None,
                tenant_id: None,
                owner_id: None,
                search: None,
                limit: 100,
                offset: 0,
            })
            .await
            .unwrap()
            .rows
            .len(),
        0
    );
    assert!(!fixture
        .objects
        .objects
        .lock()
        .unwrap()
        .contains_key(&object_key));
}

#[tokio::test]
async fn accepted_image_record_uses_canonical_metadata() {
    let fixture = fixture().await;
    let png = encode_png(2, 2);
    let response = call(
        &fixture.router,
        "POST",
        "/admin/files/upload-url",
        &fixture.session,
        serde_json::json!({
            "filename": "photo.png",
            "content_type": "image/png",
            "expected_size": png.len()
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = body_json(response).await;
    let intent_id = value["intent_id"].as_str().unwrap().to_string();
    let object_key = value["key"].as_str().unwrap().to_string();
    fixture
        .objects
        .put(PutObject {
            key: ObjectKey::new(object_key).unwrap(),
            bytes: png.into(),
            content_type: "image/png".into(),
        })
        .await
        .unwrap();
    mark_uploaded(&fixture, &intent_id).await;
    let response = call(
        &fixture.router,
        "POST",
        &format!("/admin/files/{intent_id}/complete"),
        &fixture.session,
        Value::Null,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let value = body_json(response).await;
    assert_eq!(value["data"]["content_type"], "image/png");
    assert_eq!(value["data"]["format"], "png");
    assert_eq!(value["data"]["image_width"], 2);
    assert_eq!(value["data"]["image_height"], 2);
    assert_eq!(value["data"]["image_pixels"], 4);
    assert_eq!(value["data"]["policy_key"], "default");
}

#[tokio::test]
async fn download_sets_nosniff_and_attachment() {
    let fixture = fixture().await;
    let key = "obj-nosniff.png";
    fixture
        .objects
        .put(PutObject {
            key: ObjectKey::new(key).unwrap(),
            bytes: b"payload".to_vec().into(),
            content_type: "image/png".into(),
        })
        .await
        .unwrap();
    fixture
        .metadata
        .insert(record("f-nosniff", key, "local", "local:test"))
        .await
        .unwrap();
    let response = call(
        &fixture.router,
        "GET",
        "/admin/files/f-nosniff/download",
        &fixture.session,
        Value::Null,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get("x-content-type-options")
            .and_then(|value| value.to_str().ok()),
        Some("nosniff")
    );
    assert!(response
        .headers()
        .get(http::header::CONTENT_DISPOSITION)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .starts_with("attachment;"));
}

async fn memory_download_fixture() -> (Router, String, Arc<MemoryFileStore>) {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let service = AuthService::new(users.clone(), sessions);
    let password = service.hash_password("secret").unwrap();
    users
        .upsert(UserAccount {
            id: "alice".into(),
            username: "alice".into(),
            password: password.clone(),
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
            locale: "zh-CN".into(),
        
            is_super_admin: false,})
        .await
        .unwrap();
    let auth = shared_auth(service);
    let session = auth.login("alice", "secret").await.unwrap().session_id;
    let objects = Arc::new(MemoryObjectStore::new(b"range-key".to_vec()));
    let metadata = MemoryFileStore::shared();
    let registry = Arc::new(ObjectStoreRegistry::single(
        "local",
        "local:test",
        objects.clone(),
    ));
    let storage: SharedStorage = Arc::new(StorageState::new(
        StorageConfig {
            absolute_max_upload_bytes: 1024 * 1024,
            absolute_max_image_pixels: 4_000_000,
        },
        metadata.clone(),
        Arc::new(MemoryUploadPolicyStore::seeded()),
        registry,
        b"upload-test-key".to_vec(),
    ));
    let audit: SharedAudit = MemoryAuditLog::shared();
    let router = storage_app(auth, storage, audit);
    let key = "range.bin";
    objects
        .put(PutObject {
            key: ObjectKey::new(key).unwrap(),
            bytes: b"0123456789".to_vec().into(),
            content_type: "application/octet-stream".into(),
        })
        .await
        .unwrap();
    let mut row = record("f-range", key, "local", "local:test");
    row.name = "报告.pdf".into();
    row.size = 10;
    row.sha256 = forge_module_storage::sha256_hex(b"0123456789");
    row.content_type = Some("application/octet-stream".into());
    metadata.insert(row).await.unwrap();
    (router, session, metadata)
}

#[tokio::test]
async fn download_supports_range_etag_and_unicode_filename() {
    let (router, session, _) = memory_download_fixture().await;
    let partial = call_with_headers(
        &router,
        "GET",
        "/admin/files/f-range/download",
        &session,
        &[("range", "bytes=2-4")],
    )
    .await;
    assert_eq!(partial.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        partial
            .headers()
            .get(http::header::CONTENT_RANGE)
            .and_then(|value| value.to_str().ok()),
        Some("bytes 2-4/10")
    );
    assert_eq!(body_bytes(partial).await, b"234");

    let unsatisfiable = call_with_headers(
        &router,
        "GET",
        "/admin/files/f-range/download",
        &session,
        &[("range", "bytes=20-")],
    )
    .await;
    assert_eq!(unsatisfiable.status(), StatusCode::RANGE_NOT_SATISFIABLE);

    let etag = format!("\"{}\"", forge_module_storage::sha256_hex(b"0123456789"));
    let not_modified = call_with_headers(
        &router,
        "GET",
        "/admin/files/f-range/download",
        &session,
        &[("if-none-match", &etag)],
    )
    .await;
    assert_eq!(not_modified.status(), StatusCode::NOT_MODIFIED);

    let full = call(
        &router,
        "GET",
        "/admin/files/f-range/download",
        &session,
        Value::Null,
    )
    .await;
    assert_eq!(full.status(), StatusCode::OK);
    let disposition = full
        .headers()
        .get(http::header::CONTENT_DISPOSITION)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_string();
    assert!(disposition.contains("filename*=UTF-8''"));
}

#[tokio::test]
async fn tenant_scoped_global_session_stays_deployment_only() {
    // Platform Global on a tenant_scoped mount still resolves to deployment
    // domain and never enumerates tenant rows.
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let service = AuthService::new(users.clone(), sessions.clone());
    let password = service.hash_password("secret").unwrap();
    users
        .upsert(UserAccount {
            id: "root".into(),
            username: "root".into(),
            password: password.clone(),
            status: UserStatus::Active,
            permissions: vec![
                "storage.access".into(),
                "storage.access.all".into(),
                "storage.upload".into(),
            ],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "zh-CN".into(),
            is_super_admin: true,
        })
        .await
        .unwrap();
    let auth = shared_auth(service);
    let root_session = auth.login("root", "secret").await.unwrap().session_id;
    rebind_session_global(&sessions, &root_session).await;

    let objects = FakeObjectStore::new();
    let metadata = MemoryFileStore::shared();
    metadata
        .insert(record_deployment(
            "f-deploy",
            "deployment/uploads/f-deploy.png",
            "local",
            "local:test",
        ))
        .await
        .unwrap();
    metadata
        .insert(record_in(
            "tenant-a",
            "f-a",
            "tenant/tenant-a/uploads/f-a.png",
            "local",
            "local:test",
        ))
        .await
        .unwrap();
    let registry = Arc::new(ObjectStoreRegistry::single(
        "local",
        "local:test",
        objects.clone(),
    ));
    let storage: SharedStorage = Arc::new(StorageState::new(
        StorageConfig {
            absolute_max_upload_bytes: 1024 * 1024,
            absolute_max_image_pixels: 4_000_000,
        },
        metadata,
        Arc::new(MemoryUploadPolicyStore::seeded()),
        registry,
        b"upload-test-key".to_vec(),
    ));
    let audit: SharedAudit = MemoryAuditLog::shared();
    let router = storage_app_with_tenant(auth, storage, audit, true);

    let list = body_json(
        call(&router, "GET", "/admin/files", &root_session, Value::Null).await,
    )
    .await;
    assert_eq!(list["total"], 1);
    assert_eq!(list["data"][0]["id"], "f-deploy");
    let denied = call(
        &router,
        "GET",
        "/admin/files/f-a/download",
        &root_session,
        Value::Null,
    )
    .await;
    assert_eq!(denied.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn control_shell_lists_only_deployment_files() {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let service = AuthService::new(users.clone(), sessions.clone());
    let password = service.hash_password("secret").unwrap();
    users
        .upsert(UserAccount {
            id: "root".into(),
            username: "root".into(),
            password: password.clone(),
            status: UserStatus::Active,
            permissions: vec![
                "*".into(),
                "storage.access".into(),
                "storage.access.all".into(),
                "storage.upload".into(),
            ],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "zh-CN".into(),
            is_super_admin: true,
        })
        .await
        .unwrap();
    let auth = shared_auth(service);
    let session = auth.login("root", "secret").await.unwrap().session_id;
    rebind_session_global(&sessions, &session).await;
    let objects = FakeObjectStore::new();
    let metadata = MemoryFileStore::shared();
    metadata
        .insert(record_deployment(
            "f-deploy",
            "deployment/uploads/f-deploy.png",
            "local",
            "local:test",
        ))
        .await
        .unwrap();
    metadata
        .insert(record_in(
            "tenant-a",
            "f-a",
            "tenant/tenant-a/uploads/f-a.png",
            "local",
            "local:test",
        ))
        .await
        .unwrap();
    let registry = Arc::new(ObjectStoreRegistry::single(
        "local",
        "local:test",
        objects.clone(),
    ));
    let storage: SharedStorage = Arc::new(StorageState::new(
        StorageConfig {
            absolute_max_upload_bytes: 1024 * 1024,
            absolute_max_image_pixels: 4_000_000,
        },
        metadata,
        Arc::new(MemoryUploadPolicyStore::seeded()),
        registry,
        b"upload-test-key".to_vec(),
    ));
    let audit: SharedAudit = MemoryAuditLog::shared();
    let router = storage_app(auth, storage, audit);
    let list = body_json(call(&router, "GET", "/admin/files", &session, Value::Null).await).await;
    assert_eq!(list["total"], 1);
    assert_eq!(list["data"][0]["id"], "f-deploy");
    assert_eq!(list["data"][0]["data_scope"], "deployment");
    let denied = call(
        &router,
        "GET",
        "/admin/files/f-a/download",
        &session,
        Value::Null,
    )
    .await;
    assert_eq!(denied.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn cross_tenant_delete_is_not_found() {
    let fx = tenant_fixture().await;
    fx.metadata
        .insert(record_in(
            "tenant-b",
            "f-b",
            "uploads/f-b.png",
            "local",
            "local:test",
        ))
        .await
        .unwrap();
    let denied = call(
        &fx.router,
        "DELETE",
        "/admin/files/f-b",
        &fx.session,
        Value::Null,
    )
    .await;
    assert_eq!(denied.status(), StatusCode::NOT_FOUND);
    let row = fx.metadata.get("f-b".into()).await.unwrap().unwrap();
    assert!(row.deleted_at_unix.is_none());
}

#[tokio::test]
async fn cross_tenant_complete_is_not_found() {
    use forge_module_storage::{
        resolve_upload_policy, seeded_upload_boundary, seeded_upload_policies, FileUploadIntent,
        UploadDelivery, UploadIntentPhase,
    };

    let fx = tenant_fixture().await;
    let boundary = seeded_upload_boundary();
    let policy = seeded_upload_policies()
        .into_iter()
        .find(|policy| policy.key == "default")
        .unwrap();
    let effective = resolve_upload_policy(&boundary, &policy).unwrap();
    fx.metadata
        .create_upload_intent(FileUploadIntent {
            id: "intent-b".into(),
            object_key: "uploads/intent-b.png".into(),
            filename: "b.png".into(),
            content_type: "image/png".into(),
            expected_size: 1,
            expected_sha256: None,
            uploaded_by: "alice".into(),
            data_scope: forge_module_storage::FileDataScope::Tenant,
            tenant_id: "tenant-b".into(),
            delivery: UploadDelivery::ApiProxy,
            file_id: None,
            storage_provider: "local".into(),
            storage_fingerprint: "local:test".into(),
            expires_at_unix: 4_000_000_000,
            completed_at_unix: None,
            cleanup_attempted_at_unix: None,
            cleanup_error: None,
            policy: effective,
            phase: UploadIntentPhase::Uploaded,
            upload_lease_until_unix: None,
            uploaded_at_unix: Some(2),
        })
        .await
        .unwrap();
    let denied = call(
        &fx.router,
        "POST",
        "/admin/files/intent-b/complete",
        &fx.session,
        Value::Null,
    )
    .await;
    assert_eq!(denied.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn list_with_huge_page_number_is_ok() {
    let fx = fixture().await;
    let response = call(
        &fx.router,
        "GET",
        "/admin/files?pagination%5Bpage%5D=18446744073709551615&pagination%5BpageSize%5D=200",
        &fx.session,
        Value::Null,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn tenant_shell_hides_deployment_files() {
    let fx = tenant_fixture().await;
    fx.metadata
        .insert(record_deployment(
            "f-deploy",
            "deployment/uploads/f-deploy.png",
            "local",
            "local:test",
        ))
        .await
        .unwrap();
    fx.metadata
        .insert(record_in(
            "tenant-a",
            "f-a",
            "tenant/tenant-a/uploads/f-a.png",
            "local",
            "local:test",
        ))
        .await
        .unwrap();
    let list =
        body_json(call(&fx.router, "GET", "/admin/files", &fx.session, Value::Null).await).await;
    assert_eq!(list["total"], 1);
    assert_eq!(list["data"][0]["id"], "f-a");
    let denied = call(
        &fx.router,
        "GET",
        "/admin/files/f-deploy/download",
        &fx.session,
        Value::Null,
    )
    .await;
    assert_eq!(denied.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn upload_url_prefixes_object_key_by_scope() {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let service = AuthService::new(users.clone(), sessions.clone());
    let password = service.hash_password("secret").unwrap();
    users
        .upsert(UserAccount {
            id: "root".into(),
            username: "root".into(),
            password: password.clone(),
            status: UserStatus::Active,
            permissions: vec!["storage.upload".into(), "storage.access".into()],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "zh-CN".into(),
            is_super_admin: true,
        })
        .await
        .unwrap();
    let mut alice_attrs = AttrMap::new();
    alice_attrs.insert("tenant", "tenant-a");
    users
        .upsert(UserAccount {
            id: "alice".into(),
            username: "alice".into(),
            password: password.clone(),
            status: UserStatus::Active,
            permissions: vec!["storage.upload".into(), "storage.access".into()],
            perm_version: 1,
            deleted: false,
            attrs: alice_attrs,
            allowed_entries: vec![],
            locale: "zh-CN".into(),
            is_super_admin: false,
        })
        .await
        .unwrap();
    let auth = shared_auth(service);
    let control_session = auth.login("root", "secret").await.unwrap().session_id;
    rebind_session_global(&sessions, &control_session).await;
    let tenant_session = auth.login("alice", "secret").await.unwrap().session_id;
    let mut tenant_record = sessions.get(&tenant_session).await.unwrap().unwrap();
    tenant_record.tenant = TenantBinding::tenant("tenant-a");
    sessions.create(tenant_record).await.unwrap();

    let objects = FakeObjectStore::new();
    let metadata = MemoryFileStore::shared();
    let registry = Arc::new(ObjectStoreRegistry::single(
        "local",
        "local:test",
        objects.clone(),
    ));
    let storage: SharedStorage = Arc::new(StorageState::new(
        StorageConfig {
            absolute_max_upload_bytes: 1024 * 1024,
            absolute_max_image_pixels: 4_000_000,
        },
        metadata,
        Arc::new(MemoryUploadPolicyStore::seeded()),
        registry,
        b"upload-test-key".to_vec(),
    ));
    let audit: SharedAudit = MemoryAuditLog::shared();
    let control_router = storage_app(auth.clone(), storage.clone(), audit.clone());
    let tenant_router = storage_app_with_tenant(auth, storage, audit, true);

    let control = body_json(
        call(
            &control_router,
            "POST",
            "/admin/files/upload-url",
            &control_session,
            serde_json::json!({
                "filename": "a.png",
                "content_type": "image/png",
                "expected_size": 5
            }),
        )
        .await,
    )
    .await;
    assert!(
        control["key"]
            .as_str()
            .unwrap()
            .starts_with("deployment/uploads/"),
        "control key={}",
        control["key"]
    );

    let tenant = body_json(
        call(
            &tenant_router,
            "POST",
            "/admin/files/upload-url",
            &tenant_session,
            serde_json::json!({
                "filename": "a.png",
                "content_type": "image/png",
                "expected_size": 5
            }),
        )
        .await,
    )
    .await;
    assert!(
        tenant["key"]
            .as_str()
            .unwrap()
            .starts_with("tenant/tenant-a/uploads/"),
        "tenant key={}",
        tenant["key"]
    );
}

use forge_module_storage::*;
