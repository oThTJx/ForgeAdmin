//! ObjectStore-backed admin file routes (Plan 06 Task 3).

mod support;

use forge_admin_runtime::{MemoryAuditLog, SharedAudit};
use forge_auth::{
    shared_auth, AuthGateway, AuthService, AuthSessionMiddleware, MemorySessionStore,
    MemoryUserDirectory, UserAccount, UserStatus, SESSION_COOKIE_NAME,
};
use forge_contracts::storage::{
    ObjectKey, ObjectMetadata, ObjectStore, ObjectStoreError, ObjectStoreFuture, PutObject,
    SignDownloadRequest, SignUploadRequest, SignedDownload, SignedUpload,
};
use forge_kernel::core::AttrMap;
use forge_kernel::di::ContainerBuilder;
use forge_module_storage::{
    FileRecord, FileStore, MemoryFileStore, SharedStorage, StorageConfig, StorageState,
};
use forge_web::{execute_request, RequestParts, Router};
use http::{HeaderMap, HeaderValue, Method, StatusCode};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use support::storage_router;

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
    container: forge_kernel::di::Container,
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
    let mut b = ContainerBuilder::new();
    b.bind::<dyn AuthGateway>(move || Ok(auth.clone())).unwrap();
    b.singleton::<SharedStorage>(move || Ok(storage.clone()))
        .unwrap();
    b.singleton::<SharedAudit>(move || Ok(audit.clone()))
        .unwrap();
    let container = b.build().unwrap();
    let router = Router::new()
        .layer(Arc::new(AuthSessionMiddleware::required()))
        .merge(storage_router());

    Fixture {
        container,
        router,
        objects,
        metadata,
        session,
        other_session,
    }
}

fn env(
    container: &forge_kernel::di::Container,
    method: Method,
    path: &str,
    cookie: &str,
    body: bytes::Bytes,
) -> forge_web::RequestEnv {
    let mut headers = HeaderMap::new();
    headers.insert(
        http::header::COOKIE,
        HeaderValue::from_str(&format!("{SESSION_COOKIE_NAME}={cookie}")).unwrap(),
    );
    if !body.is_empty() {
        headers.insert(
            http::header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
    }
    let scope = container.create_scope().unwrap();
    forge_web::RequestEnv::new(
        RequestParts {
            method,
            uri: path.parse().unwrap(),
            headers,
            path_params: Default::default(),
            peer: None,
        },
        body,
        container.clone(),
        scope,
    )
}

fn body_json(response: &forge_web::WebResponse) -> serde_json::Value {
    match &response.body {
        forge_web::ResponseBody::Bytes(b) => serde_json::from_slice(b).unwrap_or_default(),
        _ => serde_json::Value::Null,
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
    let response = execute_request(
        &fx.container,
        &fx.router,
        env(
            &fx.container,
            Method::POST,
            "/admin/files",
            &fx.session,
            bytes::Bytes::from(serde_json::to_vec(&body).unwrap()),
        ),
    )
    .await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(fx.objects.put_count(), 1);
    let data = body_json(&response)["data"].clone();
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

    let denied = execute_request(
        &fx.container,
        &fx.router,
        env(
            &fx.container,
            Method::GET,
            "/admin/files/f1/download",
            &fx.other_session,
            bytes::Bytes::new(),
        ),
    )
    .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
    assert_eq!(fx.objects.get_count(), 0, "authz must run before get_bytes");

    let ok = execute_request(
        &fx.container,
        &fx.router,
        env(
            &fx.container,
            Method::GET,
            "/admin/files/f1/download",
            &fx.session,
            bytes::Bytes::new(),
        ),
    )
    .await;
    assert_eq!(ok.status, StatusCode::OK);
    assert_eq!(fx.objects.get_count(), 1);
    match ok.body {
        forge_web::ResponseBody::Bytes(b) => assert_eq!(&b[..], b"payload"),
        _ => panic!("expected bytes body"),
    }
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

    let denied = execute_request(
        &fx.container,
        &fx.router,
        env(
            &fx.container,
            Method::DELETE,
            "/admin/files/f-del",
            &fx.other_session,
            bytes::Bytes::new(),
        ),
    )
    .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
    assert_eq!(fx.objects.delete_count(), 0);

    let ok = execute_request(
        &fx.container,
        &fx.router,
        env(
            &fx.container,
            Method::DELETE,
            "/admin/files/f-del",
            &fx.session,
            bytes::Bytes::new(),
        ),
    )
    .await;
    assert_eq!(ok.status, StatusCode::OK);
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

    let response = execute_request(
        &fx.container,
        &fx.router,
        env(
            &fx.container,
            Method::GET,
            "/admin/files/orphan/download",
            &fx.session,
            bytes::Bytes::new(),
        ),
    )
    .await;
    assert_eq!(response.status, StatusCode::INTERNAL_SERVER_ERROR);
    let body = match &response.body {
        forge_web::ResponseBody::Bytes(b) => String::from_utf8_lossy(b).into_owned(),
        _ => String::new(),
    };
    assert!(
        !body.contains("missing.png"),
        "must not leak object key: {body}"
    );
    assert!(
        !body.contains("boom"),
        "must not leak backend detail: {body}"
    );
}
