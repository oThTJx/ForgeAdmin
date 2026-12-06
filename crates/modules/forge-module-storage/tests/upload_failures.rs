//! Stable failure paths: expired intent, duplicate complete, size/hash mismatch,
//! missing-object delete, expired-intent reaper (Task 14).

mod support;

use forge_admin_runtime::{AuditSink, MemoryAuditLog, SharedAudit};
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
    sha256_hex, FileRecord, FileStore, FileUploadIntent, MemoryFileStore, SharedStorage,
    StorageConfig, StorageState,
};
use forge_web::{execute_request, RequestParts, Router};
use http::{HeaderMap, HeaderValue, Method, StatusCode};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use support::storage_router;

#[derive(Default)]
struct FakeObjects {
    objects: Mutex<HashMap<String, (ObjectMetadata, Vec<u8>)>>,
    force_not_found_on_delete: Mutex<bool>,
}

impl FakeObjects {
    fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }
}

impl ObjectStore for FakeObjects {
    fn put<'a>(&'a self, object: PutObject) -> ObjectStoreFuture<'a, ObjectMetadata> {
        Box::pin(async move {
            let meta = ObjectMetadata {
                key: object.key.clone(),
                size: object.bytes.len() as u64,
                content_type: object.content_type,
                sha256: sha256_hex(&object.bytes),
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
            if *self.force_not_found_on_delete.lock().unwrap() {
                return Err(ObjectStoreError::NotFound(key.to_string()));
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
                url: "https://upload.test".into(),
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
                url: "https://dl.test".into(),
                expires_at_unix_ms: 1,
                via_proxy: false,
            })
        })
    }
}

struct Fx {
    container: forge_kernel::di::Container,
    router: Router,
    objects: Arc<FakeObjects>,
    metadata: Arc<MemoryFileStore>,
    audit: Arc<MemoryAuditLog>,
    session: String,
}

async fn fixture(quota: u64) -> Fx {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let svc = AuthService::new(users.clone(), sessions);
    let password = svc.hash_password("secret").unwrap();
    users
        .upsert(UserAccount {
            id: "u1".into(),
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
        })
        .await
        .unwrap();
    let auth = shared_auth(svc);
    let session = auth.login("alice", "secret").await.unwrap().session_id;
    let objects = FakeObjects::new();
    let metadata = MemoryFileStore::shared();
    let audit_log = MemoryAuditLog::shared();
    let audit: SharedAudit = audit_log.clone();
    let storage: SharedStorage = Arc::new(StorageState::new(
        StorageConfig {
            root: PathBuf::from("./unused"),
            max_bytes: 1024,
            allowed_exts: vec!["txt".into(), "png".into()],
            upload_intent_ttl_secs: 900,
            direct_upload: true,
            quota_bytes_per_owner: quota,
        },
        metadata.clone(),
        objects.clone(),
    ));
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
    Fx {
        container,
        router,
        objects,
        metadata,
        audit: audit_log,
        session,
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
async fn delete_missing_object_still_removes_metadata_and_audits() {
    let fx = fixture(0).await;
    fx.metadata
        .insert(FileRecord {
            id: "orphan".into(),
            name: "gone.txt".into(),
            stored_name: "missing-key.txt".into(),
            size: 3,
            content_type: Some("text/plain".into()),
            sha256: "abc".into(),
            uploaded_by: Some("u1".into()),
            created_at_unix: 1,
        })
        .await
        .unwrap();
    *fx.objects.force_not_found_on_delete.lock().unwrap() = true;

    let res = execute_request(
        &fx.container,
        &fx.router,
        env(
            &fx.container,
            Method::DELETE,
            "/admin/files/orphan",
            &fx.session,
            bytes::Bytes::new(),
        ),
    )
    .await;
    assert_eq!(res.status, StatusCode::OK);
    assert!(fx.metadata.get("orphan".into()).await.unwrap().is_none());
    let rows = fx.audit.list_recent(10).await;
    assert!(rows
        .iter()
        .any(|e| e.action == "delete" && e.record_id.as_deref() == Some("orphan")));
}

#[tokio::test]
async fn expired_intent_rejected_on_complete() {
    let fx = fixture(0).await;
    fx.metadata
        .create_upload_intent(FileUploadIntent {
            id: "exp".into(),
            object_key: "uploads/exp.txt".into(),
            filename: "exp.txt".into(),
            content_type: "text/plain".into(),
            expected_size: 4,
            uploaded_by: "u1".into(),
            expires_at_unix: 1,
            completed_at_unix: None,
        })
        .await
        .unwrap();
    fx.objects
        .put(PutObject {
            key: ObjectKey::new("uploads/exp.txt").unwrap(),
            bytes: b"data".to_vec(),
            content_type: "text/plain".into(),
        })
        .await
        .unwrap();

    let res = execute_request(
        &fx.container,
        &fx.router,
        env(
            &fx.container,
            Method::POST,
            "/admin/files/exp/complete",
            &fx.session,
            bytes::Bytes::new(),
        ),
    )
    .await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn size_mismatch_on_complete() {
    let fx = fixture(0).await;
    fx.metadata
        .create_upload_intent(FileUploadIntent {
            id: "sz".into(),
            object_key: "uploads/sz.txt".into(),
            filename: "sz.txt".into(),
            content_type: "text/plain".into(),
            expected_size: 10,
            uploaded_by: "u1".into(),
            expires_at_unix: forge_auth::unix_now() + 600,
            completed_at_unix: None,
        })
        .await
        .unwrap();
    fx.objects
        .put(PutObject {
            key: ObjectKey::new("uploads/sz.txt").unwrap(),
            bytes: b"short".to_vec(),
            content_type: "text/plain".into(),
        })
        .await
        .unwrap();

    let res = execute_request(
        &fx.container,
        &fx.router,
        env(
            &fx.container,
            Method::POST,
            "/admin/files/sz/complete",
            &fx.session,
            bytes::Bytes::new(),
        ),
    )
    .await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn hash_mismatch_query_rejected() {
    let fx = fixture(0).await;
    fx.metadata
        .create_upload_intent(FileUploadIntent {
            id: "hash".into(),
            object_key: "uploads/hash.txt".into(),
            filename: "hash.txt".into(),
            content_type: "text/plain".into(),
            expected_size: 4,
            uploaded_by: "u1".into(),
            expires_at_unix: forge_auth::unix_now() + 600,
            completed_at_unix: None,
        })
        .await
        .unwrap();
    fx.objects
        .put(PutObject {
            key: ObjectKey::new("uploads/hash.txt").unwrap(),
            bytes: b"data".to_vec(),
            content_type: "text/plain".into(),
        })
        .await
        .unwrap();

    let res = execute_request(
        &fx.container,
        &fx.router,
        env(
            &fx.container,
            Method::POST,
            "/admin/files/hash/complete?expected_sha256=deadbeef",
            &fx.session,
            bytes::Bytes::new(),
        ),
    )
    .await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn quota_blocks_upload() {
    let fx = fixture(5).await;
    use base64::Engine;
    let payload = base64::engine::general_purpose::STANDARD.encode(b"too-big-file");
    let body = serde_json::json!({
        "filename": "big.txt",
        "content_base64": payload,
    });
    let res = execute_request(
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
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn reaper_purges_expired_intents() {
    let fx = fixture(0).await;
    fx.metadata
        .create_upload_intent(FileUploadIntent {
            id: "old".into(),
            object_key: "uploads/old.txt".into(),
            filename: "old.txt".into(),
            content_type: "text/plain".into(),
            expected_size: 1,
            uploaded_by: "u1".into(),
            expires_at_unix: 1,
            completed_at_unix: None,
        })
        .await
        .unwrap();
    let res = execute_request(
        &fx.container,
        &fx.router,
        env(
            &fx.container,
            Method::POST,
            "/admin/files/reaper",
            &fx.session,
            bytes::Bytes::new(),
        ),
    )
    .await;
    assert_eq!(res.status, StatusCode::OK);
    assert!(fx
        .metadata
        .get_upload_intent("old".into())
        .await
        .unwrap()
        .is_none());
    let body = body_json(&res);
    assert_eq!(body["purged"], 1);
}
