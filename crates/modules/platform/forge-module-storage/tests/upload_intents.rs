//! Upload-intent metadata store coverage (Plan 06 Task 2).
//!
//! Postgres cases are `#[ignore]` without a live DB. Run with:
//! `FORGE_DATABASE_URL=postgres://... cargo test -p forge-module-storage --features postgres -- --ignored`

mod support;

use forge_module_storage::{
    resolve_upload_policy, seeded_upload_boundary, seeded_upload_policies, sha256_hex,
    CompleteOutcome, EffectiveUploadPolicy, FileFormat, FileListQuery, FileRecord, 
    FileUploadIntent, MemoryFileStore, StoredFiles, UploadIntentPhase, UploadIntents,
};
use image::{DynamicImage, ImageFormat};
use std::io::Cursor;

fn png_bytes(width: u32, height: u32) -> Vec<u8> {
    let mut output = Cursor::new(Vec::new());
    DynamicImage::new_rgba8(width, height)
        .write_to(&mut output, ImageFormat::Png)
        .unwrap();
    output.into_inner()
}

fn sample_policy() -> EffectiveUploadPolicy {
    let boundary = seeded_upload_boundary();
    let policy = seeded_upload_policies()
        .into_iter()
        .find(|policy| policy.key == "default")
        .unwrap();
    resolve_upload_policy(&boundary, &policy).unwrap()
}

fn sample_intent(id: &str, owner: &str) -> FileUploadIntent {
    FileUploadIntent {
        id: id.into(),
        object_key: format!("uploads/{id}.png"),
        filename: "photo.png".into(),
        content_type: "image/png".into(),
        expected_size: 12,
        expected_sha256: None,
        uploaded_by: owner.into(),
        data_scope: forge_module_storage::FileDataScope::Tenant,
        tenant_id: "default".into(),
        delivery: forge_module_storage::UploadDelivery::ApiProxy,
        file_id: None,
        storage_provider: "local".into(),
        storage_fingerprint: "local:test".into(),
        expires_at_unix: 4_000_000_000,
        completed_at_unix: None,
        cleanup_attempted_at_unix: None,
        cleanup_error: None,
        policy: sample_policy(),
        phase: UploadIntentPhase::Pending,
        upload_lease_until_unix: None,
        uploaded_at_unix: None,
    }
}

#[tokio::test]
async fn uploaded_intent_rejects_second_claim() {
    let store = MemoryFileStore::new();
    let mut intent = sample_intent("i1", "alice");
    intent.phase = UploadIntentPhase::Uploaded;
    store.create_upload_intent(intent).await.unwrap();

    let err = store
        .claim_upload_intent("i1".into(), 100, 200)
        .await
        .unwrap_err();

    assert!(err.contains("already uploaded"), "{err}");
}

#[tokio::test]
async fn upload_claim_rejects_active_lease_and_allows_expired_retry() {
    let store = MemoryFileStore::new();
    store
        .create_upload_intent(sample_intent("i2", "alice"))
        .await
        .unwrap();

    let claimed = store
        .claim_upload_intent("i2".into(), 100, 200)
        .await
        .unwrap();
    assert_eq!(claimed.phase, UploadIntentPhase::Uploading);
    assert_eq!(claimed.upload_lease_until_unix, Some(200));
    assert!(store
        .claim_upload_intent("i2".into(), 150, 250)
        .await
        .unwrap_err()
        .contains("active"));

    let reclaimed = store
        .claim_upload_intent("i2".into(), 200, 300)
        .await
        .unwrap();
    assert_eq!(reclaimed.upload_lease_until_unix, Some(300));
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
        storage_provider: "local".into(),
        storage_fingerprint: "local:test".into(),
        created_at_unix: 1_700_000_000,
        format: Some(FileFormat::Png),
        policy_key: Some("default".into()),
        policy_revision: Some(1),
        image_width: Some(1),
        image_height: Some(1),
        image_pixels: Some(1),
        data_scope: forge_module_storage::FileDataScope::Tenant,
        tenant_id: "default".into(),
        deleted_at_unix: None,
    }
}

fn record_with(id: &str, tenant_id: &str, owner: &str, name: &str) -> FileRecord {
    let mut record = sample_record(id, owner, &format!("uploads/{id}.bin"));
    record.tenant_id = tenant_id.into();
    record.name = name.into();
    record
}

#[tokio::test]
async fn memory_list_page_filters_tenant_owner_and_search() {
    let store = MemoryFileStore::new();
    store
        .insert(record_with("a", "tenant-a", "alice", "report.png"))
        .await
        .unwrap();
    store
        .insert(record_with("b", "tenant-b", "alice", "report.png"))
        .await
        .unwrap();
    store
        .insert(record_with("c", "tenant-a", "bob", "notes.txt"))
        .await
        .unwrap();
    let page = store
        .list(FileListQuery {
            data_scope: None,
            tenant_id: Some("tenant-a".into()),
            owner_id: Some("alice".into()),
            search: Some("report".into()),
            limit: 10,
            offset: 0,
        })
        .await
        .unwrap();
    assert_eq!(page.total, 1);
    assert_eq!(page.rows[0].id, "a");
}

#[tokio::test]
async fn memory_soft_delete_excludes_from_list() {
    let store = MemoryFileStore::new();
    store
        .insert(record_with("a", "default", "alice", "a.png"))
        .await
        .unwrap();
    store.mark_deleted("a".into(), 10).await.unwrap();
    let page = store
        .list(FileListQuery {
            data_scope: None,
            tenant_id: Some("default".into()),
            owner_id: None,
            search: None,
            limit: 10,
            offset: 0,
        })
        .await
        .unwrap();
    assert_eq!(page.total, 0);
    assert_eq!(store.list_deleted_before(20, 10).await.unwrap().len(), 1);
}

#[tokio::test]
async fn memory_owner_usage_excludes_soft_deleted() {
    let store = MemoryFileStore::new();
    store
        .insert(record_with("live", "default", "alice", "live.png"))
        .await
        .unwrap();
    store
        .insert(record_with("gone", "default", "alice", "gone.png"))
        .await
        .unwrap();
    store.mark_deleted("gone".into(), 10).await.unwrap();
    let used = store
        .owner_usage_bytes(Some("default".into()), "alice".into())
        .await
        .unwrap();
    assert_eq!(
        used,
        sample_record("live", "alice", "uploads/live.bin").size
    );
}

#[tokio::test]
async fn memory_owner_usage_without_tenant_sums_all_tenants() {
    let store = MemoryFileStore::new();
    store
        .insert(record_with("a", "tenant-a", "alice", "a.png"))
        .await
        .unwrap();
    store
        .insert(record_with("b", "tenant-b", "alice", "b.png"))
        .await
        .unwrap();
    let used = store.owner_usage_bytes(None, "alice".into()).await.unwrap();
    assert_eq!(used, 24);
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
    assert_eq!(got.storage_provider, "local");
    assert_eq!(got.storage_fingerprint, "local:test");
    assert_eq!(got.expires_at_unix, intent.expires_at_unix);
    assert!(got.completed_at_unix.is_none());
}

#[tokio::test]
async fn memory_intent_preserves_backend_identity() {
    let store = MemoryFileStore::new();
    let mut intent = sample_intent("intent-backend", "alice");
    intent.storage_provider = "s3".into();
    intent.storage_fingerprint = "s3:archive".into();
    store
        .create_upload_intent(intent.clone())
        .await
        .expect("create");
    let got = store.get_upload_intent(intent.id).await.unwrap().unwrap();
    assert_eq!(got.storage_provider, "s3");
    assert_eq!(got.storage_fingerprint, "s3:archive");
}

#[tokio::test]
async fn memory_claim_expired_intents_uses_retry_lease() {
    let store = MemoryFileStore::new();
    let mut expired = sample_intent("expired", "alice");
    expired.expires_at_unix = 10;
    let mut live = sample_intent("live", "alice");
    live.expires_at_unix = 100;
    store.create_upload_intent(expired).await.unwrap();
    store.create_upload_intent(live).await.unwrap();

    let taken = store.claim_expired_intents(20, 0).await.unwrap();
    assert_eq!(taken.len(), 1);
    assert_eq!(taken[0].id, "expired");
    assert_eq!(taken[0].storage_provider, "local");
    assert!(store
        .claim_expired_intents(21, 19)
        .await
        .unwrap()
        .is_empty());
    let retried = store.claim_expired_intents(31, 30).await.unwrap();
    assert_eq!(retried.len(), 1);
    assert_eq!(retried[0].id, "expired");
    assert!(store
        .get_upload_intent("live".into())
        .await
        .unwrap()
        .is_some());
}

#[tokio::test]
async fn expired_intent_is_retained_until_cleanup_completes() {
    let store = MemoryFileStore::new();
    let mut expired = sample_intent("cleanup", "alice");
    expired.expires_at_unix = 1;
    store.create_upload_intent(expired.clone()).await.unwrap();
    let taken = store.claim_expired_intents(2, 0).await.unwrap();
    assert_eq!(taken[0].object_key, expired.object_key);
    assert!(store.get_upload_intent(expired.id).await.unwrap().is_some());
    store.delete_upload_intent("cleanup".into()).await.unwrap();
    assert!(store
        .get_upload_intent("cleanup".into())
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn memory_complete_is_one_time() {
    let store = MemoryFileStore::new();
    let mut intent = sample_intent("intent-2", "bob");
    intent.phase = UploadIntentPhase::Uploaded;
    intent.uploaded_at_unix = Some(1);
    store
        .create_upload_intent(intent.clone())
        .await
        .expect("create");
    let record = sample_record("file-2", "bob", &intent.object_key);
    store
        .complete_upload_intent("intent-2".into(), record.clone(), 0)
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
    let outcome = store
        .complete_upload_intent("intent-2".into(), record, 0)
        .await
        .expect("idempotent completion");
    assert_eq!(outcome, CompleteOutcome::AlreadyCompleted);
}

#[tokio::test]
async fn memory_missing_intent_fails() {
    let store = MemoryFileStore::new();
    let err = store
        .complete_upload_intent(
            "missing".into(),
            sample_record("file-x", "carol", "uploads/x.png"),
            0,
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

    fn database_url() -> Option<String> {
        std::env::var("FORGE_DATABASE_URL")
            .ok()
            .filter(|url| !url.trim().is_empty())
    }

    async fn open_store() -> PgFileStore {
        let url = database_url().expect("FORGE_DATABASE_URL");
        let db = PgDatabase::connect(&url).await.expect("connect");
        let store = PgFileStore::new(db);
        store.ensure_schema().await.expect("schema");
        store
    }

    async fn mark_uploaded(store: &PgFileStore, intent_id: &str) {
        let now = forge_auth::unix_now();
        store
            .claim_upload_intent(intent_id.to_string(), now, now + 300)
            .await
            .unwrap();
        store
            .mark_upload_intent_uploaded(intent_id.to_string(), now)
            .await
            .unwrap();
    }

    #[tokio::test]
    #[ignore = "requires FORGE_DATABASE_URL"]
    async fn pg_create_get_complete_roundtrip() {
        let store = open_store().await;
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
        assert_eq!(got.storage_provider, "local");
        assert_eq!(got.storage_fingerprint, "local:test");
        assert!(got.completed_at_unix.is_none());
        mark_uploaded(&store, &intent_id).await;

        store
            .complete_upload_intent(
                intent_id.clone(),
                sample_record(&file_id, "dave", &intent.object_key),
                0,
            )
            .await
            .expect("complete");
        let done = store.get_upload_intent(intent_id).await.unwrap().unwrap();
        assert!(done.completed_at_unix.is_some());
        let file = store.get(file_id).await.unwrap().expect("file");
        assert_eq!(file.storage_provider, "local");
        assert_eq!(file.storage_fingerprint, "local:test");
    }

    #[tokio::test]
    #[ignore = "requires FORGE_DATABASE_URL"]
    async fn pg_claim_expired_intents_uses_retry_lease() {
        let store = open_store().await;
        let suffix = unique_suffix();
        let expired_id = format!("intent-expired-{suffix}");
        let mut expired = sample_intent(&expired_id, "frank");
        expired.expires_at_unix = 10;
        store.create_upload_intent(expired).await.unwrap();

        let taken = store.claim_expired_intents(20, 0).await.unwrap();
        assert!(taken.iter().any(|intent| intent.id == expired_id));
        assert!(!store
            .claim_expired_intents(21, 19)
            .await
            .unwrap()
            .iter()
            .any(|intent| intent.id == expired_id));
    }

    #[tokio::test]
    #[ignore = "requires FORGE_DATABASE_URL"]
    async fn pg_complete_rolls_back_when_file_insert_conflicts() {
        let store = open_store().await;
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
        mark_uploaded(&store, &intent_id).await;

        let err = store
            .complete_upload_intent(
                intent_id.clone(),
                sample_record(&file_id, "erin", &intent.object_key),
                0,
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

    #[tokio::test]
    #[ignore = "requires FORGE_DATABASE_URL"]
    async fn pg_complete_enforces_quota_inside_transaction() {
        let store = open_store().await;
        let suffix = unique_suffix();
        let owner = format!("quota-{suffix}");
        store
            .insert(sample_record(
                &format!("file-existing-{suffix}"),
                &owner,
                "uploads/existing.png",
            ))
            .await
            .unwrap();
        let intent_id = format!("intent-quota-{suffix}");
        let intent = sample_intent(&intent_id, &owner);
        store.create_upload_intent(intent.clone()).await.unwrap();
        mark_uploaded(&store, &intent_id).await;
        let err = store
            .complete_upload_intent(
                intent_id.clone(),
                sample_record(&format!("file-quota-{suffix}"), &owner, &intent.object_key),
                20,
            )
            .await
            .expect_err("quota");
        assert!(err.contains("quota"), "{err}");
        assert!(store.get_upload_intent(intent_id).await.unwrap().is_some());
    }
}

mod http {
    use crate::support::{body_json, call, call_raw, storage_app};
    use axum::Router;
    use forge_admin_runtime::{MemoryAuditLog, SharedAudit};
    use forge_auth::{
        shared_auth, AuthService, MemorySessionStore, MemoryUserDirectory, UserAccount, UserStatus,
    };
    use forge_contracts::storage::{
        ObjectByteStream, ObjectKey, ObjectMetadata, ObjectRead, ObjectStore, ObjectStoreError,
        ObjectStoreFuture, PresignedUpload, PutObject,
    };
    use forge_kernel::core::AttrMap;
    use forge_module_storage::{
        BoundaryDraft, FileUploadIntent, MemoryFileStore, MemoryUploadPolicyStore,
        SharedStorage, StorageConfig, StorageState, UploadDelivery,
        UploadIntentPhase, UploadIntents,
    };
    use forge_storage::{sign_upload_token, ObjectStoreRegistry};
    use futures_util::StreamExt;
    use http::StatusCode;
    use serde_json::{json, Value};
    use std::collections::{BTreeMap, HashMap};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    #[derive(Default)]
    struct FakeObjectStore {
        objects: Mutex<HashMap<String, (ObjectMetadata, bytes::Bytes)>>,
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
                    ..ObjectMetadata::from_bytes(
                        &object.key,
                        object.bytes.as_ref(),
                        object.content_type,
                    )
                };
                self.objects.lock().unwrap().insert(
                    object.key.as_str().to_string(),
                    (meta.clone(), object.bytes),
                );
                Ok(meta)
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
                let meta = ObjectMetadata::from_bytes(&key, bytes.as_ref(), content_type);
                self.objects
                    .lock()
                    .unwrap()
                    .insert(key.as_str().to_string(), (meta.clone(), bytes));
                Ok(meta)
            })
        }
        fn open<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ObjectRead> {
            Box::pin(async move {
                *self.gets.lock().unwrap() += 1;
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
    }

    struct PresignStore {
        inner: Arc<FakeObjectStore>,
    }

    impl ObjectStore for PresignStore {
        fn put<'a>(&'a self, object: PutObject) -> ObjectStoreFuture<'a, ObjectMetadata> {
            self.inner.put(object)
        }
        fn put_stream<'a>(
            &'a self,
            key: ObjectKey,
            content_type: String,
            max_bytes: u64,
            body: ObjectByteStream,
        ) -> ObjectStoreFuture<'a, ObjectMetadata> {
            self.inner.put_stream(key, content_type, max_bytes, body)
        }
        fn open<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ObjectRead> {
            self.inner.open(key)
        }
        fn head<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ObjectMetadata> {
            self.inner.head(key)
        }
        fn delete<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ()> {
            self.inner.delete(key)
        }
        fn presign_put<'a>(
            &'a self,
            key: &'a ObjectKey,
            content_type: &'a str,
            expires: Duration,
        ) -> ObjectStoreFuture<'a, PresignedUpload> {
            Box::pin(async move {
                let mut headers = BTreeMap::new();
                headers.insert("content-type".into(), content_type.to_string());
                Ok(PresignedUpload {
                    url: format!(
                        "https://cdn.example.com/bucket/{}?X-Amz-Signature=x",
                        key.as_str()
                    ),
                    method: "PUT".into(),
                    headers,
                    expires_at_unix: forge_auth::unix_now() + expires.as_secs(),
                })
            })
        }
    }

    struct Fx {
        router: Router,
        objects: Arc<FakeObjectStore>,
        metadata: Arc<MemoryFileStore>,
        storage: SharedStorage,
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
                
                    is_super_admin: false,})
                .await
                .unwrap();
        }
        let auth = shared_auth(svc);
        let alice = auth.login("alice", "secret").await.unwrap().session_id;
        let bob = auth.login("bob", "secret").await.unwrap().session_id;
        let objects = FakeObjectStore::new();
        let metadata = MemoryFileStore::shared();
        let store: Arc<dyn ObjectStore> = if direct_upload {
            Arc::new(PresignStore {
                inner: objects.clone(),
            })
        } else {
            objects.clone()
        };
        let registry = Arc::new(ObjectStoreRegistry::single("local", "local:test", store));
        let storage: SharedStorage = Arc::new(StorageState::new(
            StorageConfig {
                absolute_max_upload_bytes: 1024 * 1024,
                absolute_max_image_pixels: 4_000_000,
            },
            metadata.clone(),
            std::sync::Arc::new(MemoryUploadPolicyStore::seeded()),
            registry,
            b"test-upload-key".to_vec(),
        ));
        let audit: SharedAudit = MemoryAuditLog::shared();
        let router = storage_app(auth, storage.clone(), audit);
        Fx {
            router,
            objects,
            metadata,
            storage,
            alice,
            bob,
        }
    }

    #[tokio::test]
    async fn upload_url_returns_direct_when_backend_presigns() {
        let fx = fx(true).await;
        let body = body_json(
            call(
                &fx.router,
                "POST",
                "/admin/files/upload-url",
                &fx.alice,
                json!({
                    "filename": "a.png",
                    "content_type": "image/png",
                    "expected_size": 7
                }),
            )
            .await,
        )
        .await;
        assert_eq!(body["delivery"], "direct");
        assert_eq!(body["method"], "PUT");
        assert_eq!(body["headers"]["content-type"], "image/png");
        assert!(!body["url"].as_str().unwrap().contains("/files/upload"));
    }

    #[tokio::test]
    async fn proxy_put_rejects_direct_intent() {
        let fx = fx(true).await;
        let bytes = super::png_bytes(1, 1);
        let mut intent = super::sample_intent("direct-1", "alice");
        intent.delivery = UploadDelivery::Direct;
        intent.expected_size = bytes.len() as u64;
        fx.metadata
            .create_upload_intent(intent.clone())
            .await
            .unwrap();
        let token = sign_upload_token(
            b"test-upload-key",
            &intent.id,
            &intent.object_key,
            &intent.content_type,
            intent.expected_size,
            &intent.policy.digest().unwrap(),
            intent.expires_at_unix * 1000,
        );
        let response = call_raw(
            &fx.router,
            "PUT",
            &format!("/files/upload?token={token}"),
            "x",
            bytes,
            Some("image/png"),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn capabilities_report_proxy_without_presign_support() {
        let fx = fx(false).await;
        let body = body_json(
            call(
                &fx.router,
                "GET",
                "/admin/files/capabilities",
                &fx.alice,
                Value::Null,
            )
            .await,
        )
        .await;
        assert_eq!(body["upload_mode"], "api_proxy");
    }

    async fn issue_intent(fx: &Fx) -> (String, String, Vec<u8>) {
        let bytes = super::png_bytes(2, 2);
        let body = serde_json::json!({
            "filename": "photo.png",
            "content_type": "image/png",
            "expected_size": bytes.len()
        });
        let response = call(
            &fx.router,
            "POST",
            "/admin/files/upload-url",
            &fx.alice,
            body,
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let v = body_json(response).await;
        (
            v["intent_id"].as_str().unwrap().to_string(),
            v["key"].as_str().unwrap().to_string(),
            bytes,
        )
    }

    async fn mark_uploaded(fx: &Fx, intent_id: &str) {
        let now = forge_auth::unix_now();
        fx.metadata
            .claim_upload_intent(intent_id.to_string(), now, now + 300)
            .await
            .unwrap();
        fx.metadata
            .mark_upload_intent_uploaded(intent_id.to_string(), now)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn generic_route_rejects_client_policy_key() {
        let fx = fx(false).await;
        let response = call(
            &fx.router,
            "POST",
            "/admin/files/upload-url",
            &fx.alice,
            serde_json::json!({
                "filename": "photo.png",
                "content_type": "image/png",
                "expected_size": 5,
                "policy_key": "document"
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn in_flight_intent_keeps_policy_snapshot_after_boundary_update() {
        let fx = fx(false).await;
        let (intent_id, object_key, _) = issue_intent(&fx).await;
        let before = fx
            .metadata
            .get_upload_intent(intent_id.clone())
            .await
            .unwrap()
            .unwrap();
        let boundary = fx.storage.policy_store().get_boundary().await.unwrap();
        let mut draft: BoundaryDraft = boundary.clone().into();
        draft.max_file_bytes = 30 * 1024 * 1024;
        fx.storage
            .policy_store()
            .update_boundary(boundary.revision, draft, "admin".into())
            .await
            .unwrap();
        let after = fx
            .metadata
            .get_upload_intent(intent_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(after.object_key, object_key);
        assert_eq!(after.policy, before.policy);
        assert_eq!(after.policy.max_file_bytes, 20 * 1024 * 1024);
    }

    #[tokio::test]
    async fn upload_url_and_complete_success() {
        let fx = fx(true).await;
        let (intent_id, key, bytes) = issue_intent(&fx).await;
        fx.objects
            .put(PutObject {
                key: ObjectKey::new(key.clone()).unwrap(),
                bytes: bytes.into(),
                content_type: "image/png".into(),
            })
            .await
            .unwrap();
        mark_uploaded(&fx, &intent_id).await;
        let response = call(
            &fx.router,
            "POST",
            &format!("/admin/files/{intent_id}/complete"),
            &fx.alice,
            Value::Null,
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let v = body_json(response).await;
        assert_eq!(v["data"]["stored_name"], key);
        assert_eq!(v["data"]["format"], "png");
        assert_eq!(v["data"]["content_type"], "image/png");
        assert!(fx.objects.get_count() >= 1);
    }

    #[tokio::test]
    async fn foreign_owner_cannot_complete() {
        let fx = fx(true).await;
        let (intent_id, key, bytes) = issue_intent(&fx).await;
        fx.objects
            .put(PutObject {
                key: ObjectKey::new(key).unwrap(),
                bytes: bytes.into(),
                content_type: "image/png".into(),
            })
            .await
            .unwrap();
        let response = call(
            &fx.router,
            "POST",
            &format!("/admin/files/{intent_id}/complete"),
            &fx.bob,
            Value::Null,
        )
        .await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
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
            expected_sha256: None,
            uploaded_by: "alice".into(),
            data_scope: forge_module_storage::FileDataScope::Tenant,
            tenant_id: "default".into(),
            delivery: forge_module_storage::UploadDelivery::ApiProxy,
            file_id: None,
            storage_provider: "local".into(),
            storage_fingerprint: "local:test".into(),
            expires_at_unix: 1,
            completed_at_unix: None,
            cleanup_attempted_at_unix: None,
            cleanup_error: None,
            policy: super::sample_policy(),
            phase: UploadIntentPhase::Pending,
            upload_lease_until_unix: None,
            uploaded_at_unix: None,
        };
        fx.metadata.create_upload_intent(intent).await.unwrap();
        let response = call(
            &fx.router,
            "POST",
            "/admin/files/expired/complete",
            &fx.alice,
            Value::Null,
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn missing_object_fails() {
        let fx = fx(true).await;
        let (intent_id, _, _) = issue_intent(&fx).await;
        mark_uploaded(&fx, &intent_id).await;
        let response = call(
            &fx.router,
            "POST",
            &format!("/admin/files/{intent_id}/complete"),
            &fx.alice,
            Value::Null,
        )
        .await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn oversized_head_deletes_without_get_bytes() {
        let fx = fx(true).await;
        let (intent_id, key, bytes) = issue_intent(&fx).await;
        fx.objects
            .put(PutObject {
                key: ObjectKey::new(key.clone()).unwrap(),
                bytes: vec![0u8; bytes.len() + 80].into(),
                content_type: "image/png".into(),
            })
            .await
            .unwrap();
        mark_uploaded(&fx, &intent_id).await;
        let before = fx.objects.get_count();
        let response = call(
            &fx.router,
            "POST",
            &format!("/admin/files/{intent_id}/complete"),
            &fx.alice,
            Value::Null,
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(fx.objects.get_count(), before, "must not call get_bytes");
        assert!(fx.objects.deleted().iter().any(|k| k == &key));
    }

    #[tokio::test]
    async fn wrong_content_type_deletes_best_effort() {
        let fx = fx(true).await;
        let (intent_id, key, bytes) = issue_intent(&fx).await;
        fx.objects
            .put(PutObject {
                key: ObjectKey::new(key.clone()).unwrap(),
                bytes: bytes.into(),
                content_type: "application/octet-stream".into(),
            })
            .await
            .unwrap();
        mark_uploaded(&fx, &intent_id).await;
        let response = call(
            &fx.router,
            "POST",
            &format!("/admin/files/{intent_id}/complete"),
            &fx.alice,
            Value::Null,
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert!(fx.objects.deleted().iter().any(|k| k == &key));
    }

    #[tokio::test]
    async fn already_completed_intent_returns_same_record() {
        let fx = fx(true).await;
        let (intent_id, key, bytes) = issue_intent(&fx).await;
        fx.objects
            .put(PutObject {
                key: ObjectKey::new(key).unwrap(),
                bytes: bytes.into(),
                content_type: "image/png".into(),
            })
            .await
            .unwrap();
        mark_uploaded(&fx, &intent_id).await;
        let first = body_json(
            call(
                &fx.router,
                "POST",
                &format!("/admin/files/{intent_id}/complete"),
                &fx.alice,
                Value::Null,
            )
            .await,
        )
        .await;
        let second = call(
            &fx.router,
            "POST",
            &format!("/admin/files/{intent_id}/complete"),
            &fx.alice,
            Value::Null,
        )
        .await;
        assert_eq!(second.status(), StatusCode::OK);
        assert_eq!(first["data"]["id"], body_json(second).await["data"]["id"]);
    }
}

