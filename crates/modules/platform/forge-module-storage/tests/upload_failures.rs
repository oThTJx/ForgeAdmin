//! Stable upload, delete, quota, and reaper failure paths.

mod support;

use axum::Router;
use forge_admin_runtime::{AuditSink, MemoryAuditLog, SharedAudit};
use forge_auth::{
    shared_auth, AuthService, MemorySessionStore, MemoryUserDirectory, UserAccount, UserStatus,
};
use forge_contracts::storage::{
    ObjectByteStream, ObjectKey, ObjectMetadata, ObjectRead, ObjectStore, ObjectStoreError,
    ObjectStoreFuture, PutObject,
};
use forge_jobs::{JobHandler, JobInvokeContext, JobPrincipal};
use forge_kernel::context::{ExecutionContext, JobContext};
use forge_kernel::core::AttrMap;
use forge_module_storage::{
    resolve_upload_policy, seeded_upload_boundary, seeded_upload_policies, EffectiveUploadPolicy,
    FileRecord, FileUploadIntent, MemoryFileStore, MemoryUploadPolicyStore,
    PurgeDeletedFilesJob, ReapUploadIntentsJob, SharedStorage, StorageConfig, StorageState,
    UploadIntentPhase,
};
use forge_storage::ObjectStoreRegistry;
use futures_util::StreamExt;
use http::StatusCode;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use support::{body_json, call, storage_app};

fn sample_policy() -> EffectiveUploadPolicy {
    let boundary = seeded_upload_boundary();
    let policy = seeded_upload_policies()
        .into_iter()
        .find(|policy| policy.key == "default")
        .unwrap();
    resolve_upload_policy(&boundary, &policy).unwrap()
}

#[derive(Default)]
struct FakeObjects {
    objects: Mutex<HashMap<String, (ObjectMetadata, bytes::Bytes)>>,
    force_not_found_on_delete: Mutex<bool>,
    force_error_on_delete: Mutex<bool>,
    deletes: Mutex<Vec<String>>,
}

impl FakeObjects {
    fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }
}

impl ObjectStore for FakeObjects {
    fn put<'a>(&'a self, object: PutObject) -> ObjectStoreFuture<'a, ObjectMetadata> {
        Box::pin(async move {
            let metadata =
                ObjectMetadata::from_bytes(&object.key, object.bytes.as_ref(), object.content_type);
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
            self.objects
                .lock()
                .unwrap()
                .insert(key.as_str().to_string(), (metadata.clone(), bytes));
            Ok(metadata)
        })
    }

    fn open<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ObjectRead> {
        Box::pin(async move {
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
            if *self.force_not_found_on_delete.lock().unwrap() {
                return Err(ObjectStoreError::NotFound(key.to_string()));
            }
            if *self.force_error_on_delete.lock().unwrap() {
                return Err(ObjectStoreError::Backend("delete unavailable".into()));
            }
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
    objects: Arc<FakeObjects>,
    metadata: Arc<MemoryFileStore>,
    audit: Arc<MemoryAuditLog>,
    session: String,
    storage: SharedStorage,
}

async fn fixture(quota: u64) -> Fixture {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let service = AuthService::new(users.clone(), sessions);
    let password = service.hash_password("secret").unwrap();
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
        
            is_super_admin: false,})
        .await
        .unwrap();
    let auth = shared_auth(service);
    let session = auth.login("alice", "secret").await.unwrap().session_id;
    let objects = FakeObjects::new();
    let metadata = MemoryFileStore::shared();
    let registry = Arc::new(ObjectStoreRegistry::single(
        "local",
        "local:test",
        objects.clone(),
    ));
    let audit_log = MemoryAuditLog::shared();
    let audit: SharedAudit = audit_log.clone();
    let storage: SharedStorage = Arc::new(StorageState::new(
        StorageConfig {
            absolute_max_upload_bytes: 1024,
            absolute_max_image_pixels: 4_000_000,
        },
        metadata.clone(),
        Arc::new(
            MemoryUploadPolicyStore::new(
                forge_module_storage::UploadBoundary {
                    quota_bytes_per_owner: quota,
                    ..seeded_upload_boundary()
                },
                seeded_upload_policies(),
            )
            .expect("policy store"),
        ),
        registry,
        b"upload-test-key".to_vec(),
    ));
    let router = storage_app(auth, storage.clone(), audit);
    Fixture {
        router,
        objects,
        metadata,
        audit: audit_log,
        session,
        storage,
    }
}

fn sample_record(id: &str, key: &str) -> FileRecord {
    FileRecord {
        id: id.into(),
        name: "gone.txt".into(),
        stored_name: key.into(),
        size: 3,
        content_type: Some("text/plain".into()),
        sha256: "abc".into(),
        uploaded_by: Some("u1".into()),
        storage_provider: "local".into(),
        storage_fingerprint: "local:test".into(),
        created_at_unix: 1,
        format: Some(forge_module_storage::FileFormat::Txt),
        policy_key: Some("default".into()),
        policy_revision: Some(1),
        image_width: None,
        image_height: None,
        image_pixels: None,
        data_scope: forge_module_storage::FileDataScope::Tenant,
        tenant_id: "default".into(),
        deleted_at_unix: None,
    }
}

fn intent(id: &str, key: &str, size: u64, expires_at_unix: u64) -> FileUploadIntent {
    FileUploadIntent {
        id: id.into(),
        object_key: key.into(),
        filename: "file.txt".into(),
        content_type: "text/plain".into(),
        expected_size: size,
        expected_sha256: None,
        uploaded_by: "u1".into(),
        data_scope: forge_module_storage::FileDataScope::Tenant,
        tenant_id: "default".into(),
        delivery: forge_module_storage::UploadDelivery::ApiProxy,
        file_id: None,
        storage_provider: "local".into(),
        storage_fingerprint: "local:test".into(),
        expires_at_unix,
        completed_at_unix: None,
        cleanup_attempted_at_unix: None,
        cleanup_error: None,
        policy: sample_policy(),
        phase: UploadIntentPhase::Pending,
        upload_lease_until_unix: None,
        uploaded_at_unix: None,
    }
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
async fn delete_missing_object_still_removes_metadata_and_audits() {
    let fixture = fixture(0).await;
    fixture
        .metadata
        .insert(sample_record("orphan", "missing-key.txt"))
        .await
        .unwrap();
    *fixture.objects.force_not_found_on_delete.lock().unwrap() = true;
    let response = call(
        &fixture.router,
        "DELETE",
        "/admin/files/orphan",
        &fixture.session,
        Value::Null,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let row = fixture
        .metadata
        .get("orphan".into())
        .await
        .unwrap()
        .expect("soft delete keeps the metadata row");
    assert!(row.deleted_at_unix.is_some());
    assert!(fixture.objects.deletes.lock().unwrap().is_empty());
    assert!(fixture
        .audit
        .list_recent(10)
        .await
        .iter()
        .any(|entry| entry.action == "delete" && entry.record_id.as_deref() == Some("orphan")));
}

#[tokio::test]
async fn expired_intent_rejected_on_complete() {
    let fixture = fixture(0).await;
    fixture
        .metadata
        .create_upload_intent(intent("exp", "uploads/exp.txt", 4, 1))
        .await
        .unwrap();
    let response = call(
        &fixture.router,
        "POST",
        "/admin/files/exp/complete",
        &fixture.session,
        Value::Null,
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn size_mismatch_on_complete_deletes_object() {
    let fixture = fixture(0).await;
    fixture
        .metadata
        .create_upload_intent(intent(
            "sz",
            "uploads/sz.txt",
            10,
            forge_auth::unix_now() + 600,
        ))
        .await
        .unwrap();
    fixture
        .objects
        .put(PutObject {
            key: ObjectKey::new("uploads/sz.txt").unwrap(),
            bytes: b"short".to_vec().into(),
            content_type: "text/plain".into(),
        })
        .await
        .unwrap();
    mark_uploaded(&fixture, "sz").await;
    let response = call(
        &fixture.router,
        "POST",
        "/admin/files/sz/complete",
        &fixture.session,
        Value::Null,
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(fixture
        .objects
        .deletes
        .lock()
        .unwrap()
        .contains(&"uploads/sz.txt".into()));
}

#[tokio::test]
async fn repeated_complete_returns_the_same_record() {
    let fx = fixture(0).await;
    fx.metadata
        .create_upload_intent(intent(
            "idem",
            "uploads/idem.txt",
            5,
            forge_auth::unix_now() + 600,
        ))
        .await
        .unwrap();
    fx.objects
        .put(PutObject {
            key: ObjectKey::new("uploads/idem.txt").unwrap(),
            bytes: b"hello".to_vec().into(),
            content_type: "text/plain".into(),
        })
        .await
        .unwrap();
    mark_uploaded(&fx, "idem").await;
    let path = "/admin/files/idem/complete";
    let first = body_json(call(&fx.router, "POST", path, &fx.session, Value::Null).await).await;
    let second = call(&fx.router, "POST", path, &fx.session, Value::Null).await;
    assert_eq!(second.status(), StatusCode::OK);
    assert_eq!(first["data"]["id"], body_json(second).await["data"]["id"]);
}

#[tokio::test]
async fn completed_soft_deleted_intent_does_not_delete_object() {
    let fx = fixture(0).await;
    let key = "uploads/soft.txt";
    fx.objects
        .put(PutObject {
            key: ObjectKey::new(key).unwrap(),
            bytes: b"hello".to_vec().into(),
            content_type: "text/plain".into(),
        })
        .await
        .unwrap();
    let mut seeded = intent("soft", key, 5, forge_auth::unix_now() + 600);
    seeded.phase = UploadIntentPhase::Completed;
    seeded.completed_at_unix = Some(forge_auth::unix_now());
    seeded.file_id = Some("file-soft".into());
    fx.metadata.create_upload_intent(seeded).await.unwrap();
    let mut row = sample_record("file-soft", key);
    row.size = 5;
    row.sha256 = forge_module_storage::sha256_hex(b"hello");
    row.content_type = Some("text/plain".into());
    row.deleted_at_unix = Some(forge_auth::unix_now());
    fx.metadata.insert(row).await.unwrap();

    let response = call(
        &fx.router,
        "POST",
        "/admin/files/soft/complete",
        &fx.session,
        Value::Null,
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(
        fx.objects.deletes.lock().unwrap().is_empty(),
        "soft-deleted completion must keep object bytes for purge"
    );
    assert!(fx.objects.head(&ObjectKey::new(key).unwrap()).await.is_ok());
}

#[tokio::test]
async fn declared_sha256_mismatch_deletes_object() {
    let fx = fixture(0).await;
    let mut seeded = intent("sha", "uploads/sha.txt", 5, forge_auth::unix_now() + 600);
    seeded.expected_sha256 = Some("0".repeat(64));
    fx.metadata.create_upload_intent(seeded).await.unwrap();
    fx.objects
        .put(PutObject {
            key: ObjectKey::new("uploads/sha.txt").unwrap(),
            bytes: b"hello".to_vec().into(),
            content_type: "text/plain".into(),
        })
        .await
        .unwrap();
    mark_uploaded(&fx, "sha").await;
    let response = call(
        &fx.router,
        "POST",
        "/admin/files/sha/complete",
        &fx.session,
        Value::Null,
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(fx
        .objects
        .deletes
        .lock()
        .unwrap()
        .contains(&"uploads/sha.txt".into()));
}

#[tokio::test]
async fn quota_exceeded_on_complete_deletes_uploaded_object() {
    let fixture = fixture(100).await;
    let mut existing = sample_record("existing", "uploads/existing.txt");
    existing.size = 50;
    fixture.metadata.insert(existing).await.unwrap();
    let mut seeded = intent("q", "uploads/q.txt", 60, forge_auth::unix_now() + 600);
    seeded.policy.quota_bytes_per_owner = 100;
    fixture.metadata.create_upload_intent(seeded).await.unwrap();
    fixture
        .objects
        .put(PutObject {
            key: ObjectKey::new("uploads/q.txt").unwrap(),
            bytes: vec![b'a'; 60].into(),
            content_type: "text/plain".into(),
        })
        .await
        .unwrap();
    mark_uploaded(&fixture, "q").await;
    let response = call(
        &fixture.router,
        "POST",
        "/admin/files/q/complete",
        &fixture.session,
        Value::Null,
    )
    .await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert!(fixture
        .objects
        .deletes
        .lock()
        .unwrap()
        .contains(&"uploads/q.txt".into()));
}

#[tokio::test]
async fn quota_blocks_upload_intent() {
    let fixture = fixture(5).await;
    let response = call(
        &fixture.router,
        "POST",
        "/admin/files/upload-url",
        &fixture.session,
        serde_json::json!({
            "filename": "big.txt",
            "content_type": "text/plain",
            "expected_size": 13
        }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn reaper_purges_and_deletes_expired_intent_objects() {
    let fixture = fixture(0).await;
    fixture
        .metadata
        .create_upload_intent(intent("old", "uploads/old.txt", 1, 1))
        .await
        .unwrap();
    fixture
        .objects
        .put(PutObject {
            key: ObjectKey::new("uploads/old.txt").unwrap(),
            bytes: b"x".to_vec().into(),
            content_type: "text/plain".into(),
        })
        .await
        .unwrap();
    let response = call(
        &fixture.router,
        "POST",
        "/admin/files/reaper",
        &fixture.session,
        Value::Null,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["purged"], 1);
    assert_eq!(body["objects_deleted"], 1);
    assert!(fixture
        .metadata
        .get_upload_intent("old".into())
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn reaper_retains_intent_when_object_cleanup_fails() {
    let fixture = fixture(0).await;
    fixture
        .metadata
        .create_upload_intent(intent("retry", "uploads/retry.txt", 1, 1))
        .await
        .unwrap();
    *fixture.objects.force_error_on_delete.lock().unwrap() = true;
    let response = call(
        &fixture.router,
        "POST",
        "/admin/files/reaper",
        &fixture.session,
        Value::Null,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["purged"], 0);
    assert_eq!(body["object_errors"], 1);
    let retained = fixture
        .metadata
        .get_upload_intent("retry".into())
        .await
        .unwrap()
        .expect("intent retained");
    assert!(retained.cleanup_attempted_at_unix.is_some());
    assert!(retained.cleanup_error.is_some());
}

#[tokio::test]
async fn purge_job_removes_soft_deleted_objects_and_rows() {
    let fx = fixture(0).await;
    let id = "deleted-1";
    let key = ObjectKey::new("objects/deleted.png").unwrap();
    let mut record = sample_record(id, "objects/deleted.png");
    record.deleted_at_unix = Some(forge_auth::unix_now() - 8 * 24 * 3600);
    fx.metadata.insert(record).await.unwrap();
    fx.objects
        .put(PutObject {
            key: key.clone(),
            bytes: b"payload".to_vec().into(),
            content_type: "image/png".into(),
        })
        .await
        .unwrap();
    let jc = JobContext {
        execution: ExecutionContext::new(),
        job_id: "1".into(),
        attempt: 1,
    };
    let principal = JobPrincipal::anonymous();
    let audit: SharedAudit = fx.audit.clone();
    let job = PurgeDeletedFilesJob::new(fx.storage.clone(), audit);
    job.invoke(JobInvokeContext {
        job: &jc,
        principal: &principal,
        payload: json!({"limit": 10}),
        tenant: forge_contracts::capability::TenantScope::Global,
        tenant_product_id: None,
    })
    .await
    .unwrap();
    assert!(fx.objects.head(&key).await.is_err());
    assert!(fx.metadata.get(id.into()).await.unwrap().is_none());
}

#[tokio::test]
async fn reaper_job_purges_expired_intents() {
    let fx = fixture(0).await;
    fx.metadata
        .create_upload_intent(intent(
            "exp",
            "uploads/exp.txt",
            3,
            forge_auth::unix_now() - 10,
        ))
        .await
        .unwrap();
    fx.objects
        .put(PutObject {
            key: ObjectKey::new("uploads/exp.txt").unwrap(),
            bytes: b"abc".to_vec().into(),
            content_type: "text/plain".into(),
        })
        .await
        .unwrap();
    let jc = JobContext {
        execution: ExecutionContext::new(),
        job_id: "1".into(),
        attempt: 1,
    };
    let principal = JobPrincipal::anonymous();
    let audit: SharedAudit = fx.audit.clone();
    ReapUploadIntentsJob::new(fx.storage.clone(), audit)
        .invoke(JobInvokeContext {
            job: &jc,
            principal: &principal,
            payload: json!({}),
            tenant: forge_contracts::capability::TenantScope::Global,
            tenant_product_id: None,
        })
        .await
        .unwrap();
    assert!(fx
        .objects
        .head(&ObjectKey::new("uploads/exp.txt").unwrap())
        .await
        .is_err());
    assert!(fx
        .metadata
        .get_upload_intent("exp".into())
        .await
        .unwrap()
        .is_none());
}

use forge_module_storage::*;
