//! Upload-intent metadata store coverage (Plan 06 Task 2).
//!
//! Postgres cases soft-skip without `FORGE_DATABASE_URL` when built with `--features postgres`.

mod support;

use forge_module_storage::{sha256_hex, FileRecord, FileStore, FileUploadIntent, MemoryFileStore};

fn sample_intent(id: &str, owner: &str) -> FileUploadIntent {
    FileUploadIntent {
        id: id.into(),
        object_key: format!("uploads/{id}.png"),
        filename: "photo.png".into(),
        content_type: "image/png".into(),
        expected_size: 12,
        uploaded_by: owner.into(),
        expires_at_unix: 4_000_000_000,
        completed_at_unix: None,
    }
}

fn sample_record(id: &str, owner: &str, key: &str) -> FileRecord {
    FileRecord {
        id: id.into(),
        name: "photo.png".into(),
        stored_name: key.into(),
        size: 12,
        content_type: Some("image/png".into()),
        sha256: sha256_hex(b"hello-world!"),
        uploaded_by: Some(owner.into()),
        created_at_unix: 1_700_000_000,
    }
}

#[tokio::test]
async fn memory_create_get_preserves_ownership_fields() {
    let store = MemoryFileStore::new();
    let intent = sample_intent("intent-1", "alice");
    store
        .create_upload_intent(intent.clone())
        .await
        .expect("create");
    let got = store
        .get_upload_intent("intent-1".into())
        .await
        .expect("get")
        .expect("present");
    assert_eq!(got.id, intent.id);
    assert_eq!(got.object_key, intent.object_key);
    assert_eq!(got.filename, intent.filename);
    assert_eq!(got.content_type, intent.content_type);
    assert_eq!(got.expected_size, intent.expected_size);
    assert_eq!(got.uploaded_by, "alice");
    assert_eq!(got.expires_at_unix, intent.expires_at_unix);
    assert!(got.completed_at_unix.is_none());
}

#[tokio::test]
async fn memory_complete_is_one_time() {
    let store = MemoryFileStore::new();
    let intent = sample_intent("intent-2", "bob");
    store
        .create_upload_intent(intent.clone())
        .await
        .expect("create");
    let record = sample_record("file-2", "bob", &intent.object_key);
    store
        .complete_upload_intent("intent-2".into(), record.clone())
        .await
        .expect("complete");
    let done = store
        .get_upload_intent("intent-2".into())
        .await
        .unwrap()
        .unwrap();
    assert!(done.completed_at_unix.is_some());
    assert_eq!(
        store
            .get("file-2".into())
            .await
            .unwrap()
            .unwrap()
            .stored_name,
        intent.object_key
    );
    let err = store
        .complete_upload_intent("intent-2".into(), record)
        .await
        .expect_err("already completed");
    assert!(
        err.to_lowercase().contains("already") || err.to_lowercase().contains("completed"),
        "unexpected error: {err}"
    );
}

#[tokio::test]
async fn memory_missing_intent_fails() {
    let store = MemoryFileStore::new();
    let err = store
        .complete_upload_intent(
            "missing".into(),
            sample_record("file-x", "carol", "uploads/x.png"),
        )
        .await
        .expect_err("missing");
    assert!(
        err.to_lowercase().contains("not found") || err.to_lowercase().contains("missing"),
        "unexpected error: {err}"
    );
    assert!(store.get("file-x".into()).await.unwrap().is_none());
}

#[cfg(feature = "postgres")]
mod postgres {
    use super::*;
    use forge_data_postgres::PgDatabase;
    use forge_module_storage::PgFileStore;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_suffix() -> String {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        format!("{ms}-{n}")
    }

    async fn open_store() -> Option<PgFileStore> {
        let Ok(url) = std::env::var("FORGE_DATABASE_URL") else {
            eprintln!("FORGE_DATABASE_URL unset — explicit Postgres skip");
            return None;
        };
        if url.trim().is_empty() {
            eprintln!("FORGE_DATABASE_URL empty — explicit Postgres skip");
            return None;
        }
        let db = PgDatabase::connect(&url).await.expect("connect");
        let store = PgFileStore::new(db);
        store.ensure_schema().await.expect("schema");
        Some(store)
    }

    #[tokio::test]
    async fn pg_create_get_complete_roundtrip() {
        let Some(store) = open_store().await else {
            return;
        };
        let suffix = unique_suffix();
        let intent_id = format!("intent-{suffix}");
        let file_id = format!("file-{suffix}");
        let intent = sample_intent(&intent_id, "dave");
        store
            .create_upload_intent(intent.clone())
            .await
            .expect("create");
        let got = store
            .get_upload_intent(intent_id.clone())
            .await
            .unwrap()
            .expect("intent");
        assert_eq!(got.uploaded_by, "dave");
        assert!(got.completed_at_unix.is_none());

        store
            .complete_upload_intent(
                intent_id.clone(),
                sample_record(&file_id, "dave", &intent.object_key),
            )
            .await
            .expect("complete");
        let done = store.get_upload_intent(intent_id).await.unwrap().unwrap();
        assert!(done.completed_at_unix.is_some());
        assert!(store.get(file_id).await.unwrap().is_some());
    }

    #[tokio::test]
    async fn pg_complete_rolls_back_when_file_insert_conflicts() {
        let Some(store) = open_store().await else {
            return;
        };
        let suffix = unique_suffix();
        let intent_id = format!("intent-conflict-{suffix}");
        let file_id = format!("file-conflict-{suffix}");
        let intent = sample_intent(&intent_id, "erin");
        store
            .create_upload_intent(intent.clone())
            .await
            .expect("create");

        // Pre-seed a conflicting forge_files primary key.
        store
            .insert(sample_record(&file_id, "other", "uploads/other.png"))
            .await
            .expect("preinsert");

        let err = store
            .complete_upload_intent(
                intent_id.clone(),
                sample_record(&file_id, "erin", &intent.object_key),
            )
            .await
            .expect_err("conflict");
        assert!(!err.is_empty(), "expected conflict error");

        let pending = store
            .get_upload_intent(intent_id)
            .await
            .unwrap()
            .expect("intent still present");
        assert!(
            pending.completed_at_unix.is_none(),
            "intent must stay incomplete after rolled-back complete"
        );
        let existing = store.get(file_id).await.unwrap().unwrap();
        assert_eq!(existing.stored_name, "uploads/other.png");
        assert_eq!(existing.uploaded_by.as_deref(), Some("other"));
    }
}

mod http {
    use crate::support::storage_router;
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
        FileStore, FileUploadIntent, MemoryFileStore, SharedStorage, StorageConfig, StorageState,
    };
    use forge_web::{execute_request, RequestParts, Router};
    use http::{HeaderMap, HeaderValue, Method, StatusCode};
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct FakeObjectStore {
        objects: Mutex<HashMap<String, (ObjectMetadata, Vec<u8>)>>,
        gets: Mutex<u64>,
        deletes: Mutex<Vec<String>>,
    }

    impl FakeObjectStore {
        fn new() -> Arc<Self> {
            Arc::new(Self::default())
        }
        fn get_count(&self) -> u64 {
            *self.gets.lock().unwrap()
        }
        fn deleted(&self) -> Vec<String> {
            self.deletes.lock().unwrap().clone()
        }
    }

    impl ObjectStore for FakeObjectStore {
        fn put<'a>(&'a self, object: PutObject) -> ObjectStoreFuture<'a, ObjectMetadata> {
            Box::pin(async move {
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
                *self.gets.lock().unwrap() += 1;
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
                self.objects.lock().unwrap().remove(key.as_str());
                Ok(())
            })
        }
        fn sign_upload<'a>(
            &'a self,
            req: SignUploadRequest,
        ) -> ObjectStoreFuture<'a, SignedUpload> {
            Box::pin(async move {
                Ok(SignedUpload {
                    key: req.key,
                    url: "https://example.test/presigned-put".into(),
                    expires_at_unix_ms: 9_999_999_999,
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
                    url: "https://example.test/presigned-get".into(),
                    expires_at_unix_ms: 9_999_999_999,
                    via_proxy: req.sensitive,
                })
            })
        }
    }

    struct Fx {
        container: forge_kernel::di::Container,
        router: Router,
        objects: Arc<FakeObjectStore>,
        metadata: Arc<MemoryFileStore>,
        alice: String,
        bob: String,
    }

    async fn fx(direct_upload: bool) -> Fx {
        let users = Arc::new(MemoryUserDirectory::new());
        let sessions = Arc::new(MemorySessionStore::new());
        let svc = AuthService::new(users.clone(), sessions);
        let password = svc.hash_password("secret").unwrap();
        for (id, perms) in [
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
                    permissions: perms,
                    perm_version: 1,
                    deleted: false,
                    attrs: AttrMap::new(),
                    allowed_entries: vec![],
                    locale: "zh-CN".into(),
                })
                .await
                .unwrap();
        }
        let auth = shared_auth(svc);
        let alice = auth.login("alice", "secret").await.unwrap().session_id;
        let bob = auth.login("bob", "secret").await.unwrap().session_id;
        let objects = FakeObjectStore::new();
        let metadata = MemoryFileStore::shared();
        let storage: SharedStorage = Arc::new(StorageState::new(
            StorageConfig {
                root: PathBuf::from("./unused"),
                max_bytes: 64,
                allowed_exts: vec!["png".into()],
                upload_intent_ttl_secs: 900,
                direct_upload,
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
        Fx {
            container,
            router,
            objects,
            metadata,
            alice,
            bob,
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

    fn json_body(v: &serde_json::Value) -> bytes::Bytes {
        bytes::Bytes::from(serde_json::to_vec(v).unwrap())
    }

    fn response_json(response: &forge_web::WebResponse) -> serde_json::Value {
        match &response.body {
            forge_web::ResponseBody::Bytes(b) => serde_json::from_slice(b).unwrap_or_default(),
            _ => serde_json::Value::Null,
        }
    }

    async fn issue_intent(fx: &Fx) -> (String, String) {
        let body = serde_json::json!({
            "filename": "photo.png",
            "content_type": "image/png",
            "expected_size": 5
        });
        let response = execute_request(
            &fx.container,
            &fx.router,
            env(
                &fx.container,
                Method::POST,
                "/admin/files/upload-url",
                &fx.alice,
                json_body(&body),
            ),
        )
        .await;
        assert_eq!(
            response.status,
            StatusCode::OK,
            "{:?}",
            response_json(&response)
        );
        let v = response_json(&response);
        (
            v["intent_id"].as_str().unwrap().to_string(),
            v["key"].as_str().unwrap().to_string(),
        )
    }

    #[tokio::test]
    async fn local_driver_rejects_upload_url() {
        let fx = fx(false).await;
        let body = serde_json::json!({
            "filename": "photo.png",
            "content_type": "image/png",
            "expected_size": 5
        });
        let response = execute_request(
            &fx.container,
            &fx.router,
            env(
                &fx.container,
                Method::POST,
                "/admin/files/upload-url",
                &fx.alice,
                json_body(&body),
            ),
        )
        .await;
        assert_eq!(response.status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn upload_url_and_complete_success() {
        let fx = fx(true).await;
        let (intent_id, key) = issue_intent(&fx).await;
        fx.objects
            .put(PutObject {
                key: ObjectKey::new(key.clone()).unwrap(),
                bytes: b"hello".to_vec(),
                content_type: "image/png".into(),
            })
            .await
            .unwrap();
        let response = execute_request(
            &fx.container,
            &fx.router,
            env(
                &fx.container,
                Method::POST,
                &format!("/admin/files/{intent_id}/complete"),
                &fx.alice,
                bytes::Bytes::new(),
            ),
        )
        .await;
        assert_eq!(response.status, StatusCode::OK);
        let v = response_json(&response);
        assert_eq!(v["data"]["stored_name"], key);
        assert_eq!(v["download"]["url"], "https://example.test/presigned-get");
        assert!(fx.objects.get_count() >= 1);
    }

    #[tokio::test]
    async fn foreign_owner_cannot_complete() {
        let fx = fx(true).await;
        let (intent_id, key) = issue_intent(&fx).await;
        fx.objects
            .put(PutObject {
                key: ObjectKey::new(key).unwrap(),
                bytes: b"hello".to_vec(),
                content_type: "image/png".into(),
            })
            .await
            .unwrap();
        let response = execute_request(
            &fx.container,
            &fx.router,
            env(
                &fx.container,
                Method::POST,
                &format!("/admin/files/{intent_id}/complete"),
                &fx.bob,
                bytes::Bytes::new(),
            ),
        )
        .await;
        assert_eq!(response.status, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn expired_intent_rejected() {
        let fx = fx(true).await;
        let intent = FileUploadIntent {
            id: "expired".into(),
            object_key: "uploads/expired.png".into(),
            filename: "photo.png".into(),
            content_type: "image/png".into(),
            expected_size: 5,
            uploaded_by: "alice".into(),
            expires_at_unix: 1,
            completed_at_unix: None,
        };
        fx.metadata.create_upload_intent(intent).await.unwrap();
        let response = execute_request(
            &fx.container,
            &fx.router,
            env(
                &fx.container,
                Method::POST,
                "/admin/files/expired/complete",
                &fx.alice,
                bytes::Bytes::new(),
            ),
        )
        .await;
        assert_eq!(response.status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn missing_object_fails() {
        let fx = fx(true).await;
        let (intent_id, _) = issue_intent(&fx).await;
        let response = execute_request(
            &fx.container,
            &fx.router,
            env(
                &fx.container,
                Method::POST,
                &format!("/admin/files/{intent_id}/complete"),
                &fx.alice,
                bytes::Bytes::new(),
            ),
        )
        .await;
        assert_eq!(response.status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn oversized_head_deletes_without_get_bytes() {
        let fx = fx(true).await;
        let (intent_id, key) = issue_intent(&fx).await;
        fx.objects
            .put(PutObject {
                key: ObjectKey::new(key.clone()).unwrap(),
                bytes: vec![0u8; 80],
                content_type: "image/png".into(),
            })
            .await
            .unwrap();
        let before = fx.objects.get_count();
        let response = execute_request(
            &fx.container,
            &fx.router,
            env(
                &fx.container,
                Method::POST,
                &format!("/admin/files/{intent_id}/complete"),
                &fx.alice,
                bytes::Bytes::new(),
            ),
        )
        .await;
        assert_eq!(response.status, StatusCode::BAD_REQUEST);
        assert_eq!(fx.objects.get_count(), before, "must not call get_bytes");
        assert!(fx.objects.deleted().iter().any(|k| k == &key));
    }

    #[tokio::test]
    async fn wrong_content_type_deletes_best_effort() {
        let fx = fx(true).await;
        let (intent_id, key) = issue_intent(&fx).await;
        fx.objects
            .put(PutObject {
                key: ObjectKey::new(key.clone()).unwrap(),
                bytes: b"hello".to_vec(),
                content_type: "application/octet-stream".into(),
            })
            .await
            .unwrap();
        let response = execute_request(
            &fx.container,
            &fx.router,
            env(
                &fx.container,
                Method::POST,
                &format!("/admin/files/{intent_id}/complete"),
                &fx.alice,
                bytes::Bytes::new(),
            ),
        )
        .await;
        assert_eq!(response.status, StatusCode::BAD_REQUEST);
        assert!(fx.objects.deleted().iter().any(|k| k == &key));
    }

    #[tokio::test]
    async fn already_completed_intent_rejected() {
        let fx = fx(true).await;
        let (intent_id, key) = issue_intent(&fx).await;
        fx.objects
            .put(PutObject {
                key: ObjectKey::new(key).unwrap(),
                bytes: b"hello".to_vec(),
                content_type: "image/png".into(),
            })
            .await
            .unwrap();
        let first = execute_request(
            &fx.container,
            &fx.router,
            env(
                &fx.container,
                Method::POST,
                &format!("/admin/files/{intent_id}/complete"),
                &fx.alice,
                bytes::Bytes::new(),
            ),
        )
        .await;
        assert_eq!(first.status, StatusCode::OK);
        let second = execute_request(
            &fx.container,
            &fx.router,
            env(
                &fx.container,
                Method::POST,
                &format!("/admin/files/{intent_id}/complete"),
                &fx.alice,
                bytes::Bytes::new(),
            ),
        )
        .await;
        assert_eq!(second.status, StatusCode::BAD_REQUEST);
    }
}
