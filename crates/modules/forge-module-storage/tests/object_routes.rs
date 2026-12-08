//! ObjectStore-backed admin file routes (Plan 06 Task 3).

mod support;

use axum::Router;
use forge_admin_runtime::{MemoryAuditLog, SharedAudit};
use forge_auth::{
    shared_auth, AuthService, MemorySessionStore, MemoryUserDirectory, UserAccount, UserStatus,
};
use forge_contracts::storage::{
    ObjectKey, ObjectMetadata, ObjectStore, ObjectStoreError, ObjectStoreFuture, PutObject,
    SignDownloadRequest, SignUploadRequest, SignedDownload, SignedUpload,
};
use forge_kernel::core::AttrMap;
use forge_module_storage::{
    FileRecord, FileStore, MemoryFileStore, SharedStorage, StorageConfig, StorageState,
};
use http::StatusCode;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use support::{body_bytes, body_json, call, storage_app};

#[derive(Default)]
struct FakeObjectStore {
    objects: Mutex<HashMap<String, (ObjectMetadata, Vec<u8>)>>,
    puts: Mutex<Vec<String>>,
    gets: Mutex<Vec<String>>,
    deletes: Mutex<Vec<String>>,
    fail_get: Mutex<bool>,
    fail_delete: Mutex<bool>,
}

impl FakeObjectStore {
    fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    fn put_count(&self) -> usize {
        self.puts.lock().unwrap().len()
    }

    fn get_count(&self) -> usize {
        self.gets.lock().unwrap().len()
    }

    fn delete_count(&self) -> usize {
        self.deletes.lock().unwrap().len()
    }

    fn force_get_fail(&self, v: bool) {
        *self.fail_get.lock().unwrap() = v;
    }
}

impl ObjectStore for FakeObjectStore {
    fn put<'a>(&'a self, object: PutObject) -> ObjectStoreFuture<'a, ObjectMetadata> {
        Box::pin(async move {
            self.puts
                .lock()
                .unwrap()
                .push(object.key.as_str().to_string());
            let meta = ObjectMetadata {
                key: object.key.clone(),
                size: object.bytes.len() as u64,
                content_type: object.content_type,
                sha256: forge_module_storage::sha256_hex(&object.bytes),
                created_at_unix_ms: 1,
                tags: Default::default(),
            };
            self.objects.lock().unwrap().insert(
                object.key.as_str().to_string(),
                (meta.clone(), object.bytes),
            );
            Ok(meta)
        })
    }

    fn get_bytes<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, Vec<u8>> {
        Box::pin(async move {
            self.gets.lock().unwrap().push(key.as_str().to_string());
            if *self.fail_get.lock().unwrap() {
                return Err(ObjectStoreError::Backend("boom".into()));
            }
            self.objects
                .lock()
                .unwrap()
                .get(key.as_str())
                .map(|(_, b)| b.clone())
                .ok_or_else(|| ObjectStoreError::NotFound(key.to_string()))
        })
    }

    fn head<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ObjectMetadata> {
        Box::pin(async move {
            self.objects
                .lock()
                .unwrap()
                .get(key.as_str())
                .map(|(m, _)| m.clone())
                .ok_or_else(|| ObjectStoreError::NotFound(key.to_string()))
        })
    }

    fn delete<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ()> {
        Box::pin(async move {
            self.deletes.lock().unwrap().push(key.as_str().to_string());
            if *self.fail_delete.lock().unwrap() {
                return Err(ObjectStoreError::Backend("delete failed".into()));
            }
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
                url: "https://example.test/upload".into(),
                expires_at_unix_ms: 1,
                content_type: req.content_type,
                max_bytes: req.max_bytes,
                headers: Default::default(),
            })
        })
    }

    fn sign_download<'a>(
        &'a self,
        req: SignDownloadRequest,
    ) -> ObjectStoreFuture<'a, SignedDownload> {
        Box::pin(async move {
            Ok(SignedDownload {
                key: req.key,
                url: "https://example.test/download".into(),
                expires_at_unix_ms: 1,
                via_proxy: req.sensitive,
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
    let svc = AuthService::new(users.clone(), sessions);
    let password = svc.hash_password("secret").unwrap();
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
        })
        .await
        .unwrap();
    users
        .upsert(UserAccount {
            id: "bob".into(),
            username: "bob".into(),
            password,
            status: UserStatus::Active,
            permissions: vec!["storage.access".into(), "storage.upload".into()],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "zh-CN".into(),
        })
        .await
        .unwrap();
    let auth = shared_auth(svc);
    let session = auth.login("alice", "secret").await.unwrap().session_id;
    let other_session = auth.login("bob", "secret").await.unwrap().session_id;

    let objects = FakeObjectStore::new();
    let metadata = MemoryFileStore::shared();
    let storage: SharedStorage = Arc::new(StorageState::new(
        StorageConfig {
            root: PathBuf::from("./unused"),
            max_bytes: 1024 * 1024,
            allowed_exts: vec!["png".into(), "txt".into()],
            upload_intent_ttl_secs: 900,
            direct_upload: true,
            quota_bytes_per_owner: 0,
        },
        metadata.clone(),
        objects.clone(),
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

#[tokio::test]
async fn base64_upload_calls_object_put() {
    let fx = fixture().await;
    use base64::Engine;
    let payload = base64::engine::general_purpose::STANDARD.encode(b"hello-png");
    let body = serde_json::json!({
        "filename": "a.png",
        "content_base64": payload
    });
    let response = call(&fx.router, "POST", "/admin/files", &fx.session, body).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(fx.objects.put_count(), 1);
    let data = body_json(response).await["data"].clone();
    assert_eq!(data["name"], "a.png");
    assert!(fx
        .metadata
        .get(data["id"].as_str().unwrap().into())
        .await
        .unwrap()
        .is_some());
}

#[tokio::test]
async fn download_uses_get_bytes_after_authz() {
    let fx = fixture().await;
    let key = "obj-1.png";
    let object_key = ObjectKey::new(key).unwrap();
    fx.objects
        .put(PutObject {
            key: object_key.clone(),
            bytes: b"payload".to_vec(),
            content_type: "image/png".into(),
        })
        .await
        .unwrap();
    fx.metadata
        .insert(FileRecord {
            id: "f1".into(),
            name: "a.png".into(),
            stored_name: key.into(),
            size: 7,
            content_type: Some("image/png".into()),
            sha256: forge_module_storage::sha256_hex(b"payload"),
            uploaded_by: Some("alice".into()),
            created_at_unix: 1,
        })
        .await
        .unwrap();

    let denied = call(
        &fx.router,
        "GET",
        "/admin/files/f1/download",
        &fx.other_session,
        Value::Null,
    )
    .await;
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);
    assert_eq!(fx.objects.get_count(), 0, "authz must run before get_bytes");

    let ok = call(
        &fx.router,
        "GET",
        "/admin/files/f1/download",
        &fx.session,
        Value::Null,
    )
    .await;
    assert_eq!(ok.status(), StatusCode::OK);
    assert_eq!(fx.objects.get_count(), 1);
    let b = body_bytes(ok).await;
    assert_eq!(&b[..], b"payload");
}

#[tokio::test]
async fn delete_calls_object_delete_after_authz() {
    let fx = fixture().await;
    let key = "del-1.png";
    fx.objects
        .put(PutObject {
            key: ObjectKey::new(key).unwrap(),
            bytes: b"x".to_vec(),
            content_type: "image/png".into(),
        })
        .await
        .unwrap();
    fx.metadata
        .insert(FileRecord {
            id: "f-del".into(),
            name: "a.png".into(),
            stored_name: key.into(),
            size: 1,
            content_type: Some("image/png".into()),
            sha256: "ab".into(),
            uploaded_by: Some("alice".into()),
            created_at_unix: 1,
        })
        .await
        .unwrap();

    let denied = call(
        &fx.router,
        "DELETE",
        "/admin/files/f-del",
        &fx.other_session,
        Value::Null,
    )
    .await;
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);
    assert_eq!(fx.objects.delete_count(), 0);

    let ok = call(
        &fx.router,
        "DELETE",
        "/admin/files/f-del",
        &fx.session,
        Value::Null,
    )
    .await;
    assert_eq!(ok.status(), StatusCode::OK);
    assert_eq!(fx.objects.delete_count(), 1);
    assert!(fx.metadata.get("f-del".into()).await.unwrap().is_none());
}

#[tokio::test]
async fn backend_inconsistency_returns_500_without_metadata_leak() {
    let fx = fixture().await;
    fx.metadata
        .insert(FileRecord {
            id: "orphan".into(),
            name: "a.png".into(),
            stored_name: "missing.png".into(),
            size: 1,
            content_type: Some("image/png".into()),
            sha256: "ab".into(),
            uploaded_by: Some("alice".into()),
            created_at_unix: 1,
        })
        .await
        .unwrap();
    fx.objects.force_get_fail(true);

    let response = call(
        &fx.router,
        "GET",
        "/admin/files/orphan/download",
        &fx.session,
        Value::Null,
    )
    .await;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let body = String::from_utf8_lossy(&body_bytes(response).await).into_owned();
    assert!(
        !body.contains("missing.png"),
        "must not leak object key: {body}"
    );
    assert!(
        !body.contains("boom"),
        "must not leak backend detail: {body}"
    );
}
