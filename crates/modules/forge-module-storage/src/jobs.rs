//! Background jobs: expire upload intents and purge soft-deleted files.

use crate::store::{FileRecord, FileUploadIntent, StorageState};
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_contracts::storage::{ObjectBackendRef, ObjectKey, ObjectStoreError};
use forge_jobs::{JobError, JobFuture, JobHandler, JobInvokeContext};
use serde_json::json;
use std::sync::Arc;

pub const REAP_INTENTS_JOB: &str = "storage.reap_upload_intents";
pub const PURGE_DELETED_JOB: &str = "storage.purge_deleted";

const DEFAULT_TRASH_AGE_SECS: u64 = 7 * 24 * 3600;
const DEFAULT_PURGE_LIMIT: u64 = 100;

#[derive(Debug, Clone, Default)]
pub(crate) struct ReaperReport {
    pub intents: usize,
    pub objects_deleted: usize,
    pub object_errors: usize,
}

fn backend_ref(provider: &str, fingerprint: &str) -> ObjectBackendRef {
    ObjectBackendRef {
        provider: provider.to_string(),
        fingerprint: fingerprint.to_string(),
    }
}

fn intent_backend(intent: &FileUploadIntent) -> ObjectBackendRef {
    backend_ref(&intent.storage_provider, &intent.storage_fingerprint)
}

fn record_backend(record: &FileRecord) -> ObjectBackendRef {
    backend_ref(&record.storage_provider, &record.storage_fingerprint)
}

pub(crate) async fn reap_expired_intents(state: &StorageState) -> Result<ReaperReport, String> {
    let now = forge_auth::unix_now();
    let expired = state
        .store()
        .claim_expired_intents(now, now.saturating_sub(300))
        .await?;
    let mut report = ReaperReport::default();
    for intent in expired {
        let key = match ObjectKey::new(intent.object_key.clone()) {
            Ok(key) => key,
            Err(_) => {
                report.object_errors += 1;
                let _ = state
                    .store()
                    .record_intent_cleanup_error(intent.id, "invalid object key".into())
                    .await;
                continue;
            }
        };
        let objects = match state.registry().resolve(&intent_backend(&intent)) {
            Ok(objects) => objects,
            Err(_) => {
                report.object_errors += 1;
                let _ = state
                    .store()
                    .record_intent_cleanup_error(intent.id, "storage backend unavailable".into())
                    .await;
                continue;
            }
        };
        match objects.delete(&key).await {
            Ok(()) | Err(ObjectStoreError::NotFound(_)) => {
                if state.store().delete_upload_intent(intent.id).await.is_ok() {
                    report.intents += 1;
                    report.objects_deleted += 1;
                } else {
                    report.object_errors += 1;
                }
            }
            Err(error) => {
                report.object_errors += 1;
                let _ = state
                    .store()
                    .record_intent_cleanup_error(intent.id, error.to_string())
                    .await;
            }
        }
    }
    Ok(report)
}

pub(crate) async fn purge_deleted_files(
    state: &StorageState,
    older_than_secs: u64,
    limit: u64,
) -> Result<serde_json::Value, String> {
    let now = forge_auth::unix_now();
    let before = now.saturating_sub(older_than_secs);
    let rows = state.store().list_deleted_before(before, limit).await?;
    let mut purged = 0usize;
    let mut object_errors = 0usize;
    for record in rows {
        let key = match ObjectKey::new(record.stored_name.clone()) {
            Ok(key) => key,
            Err(error) => {
                tracing::warn!(file_id = %record.id, error = %error, "purge skipped: invalid key");
                object_errors += 1;
                continue;
            }
        };
        let objects = match state.registry().resolve(&record_backend(&record)) {
            Ok(objects) => objects,
            Err(error) => {
                tracing::warn!(file_id = %record.id, error = %error, "purge skipped: backend");
                object_errors += 1;
                continue;
            }
        };
        match objects.delete(&key).await {
            Ok(()) | Err(ObjectStoreError::NotFound(_)) => {}
            Err(error) => {
                tracing::warn!(file_id = %record.id, error = %error, "purge object delete failed");
                object_errors += 1;
                continue;
            }
        }
        match state.store().purge_file(record.id.clone()).await {
            Ok(()) => purged += 1,
            Err(error) => {
                tracing::warn!(file_id = %record.id, error = %error, "purge metadata failed");
                object_errors += 1;
            }
        }
    }
    Ok(json!({
        "purged": purged,
        "object_errors": object_errors,
        "older_than_secs": older_than_secs,
        "limit": limit,
    }))
}

pub struct ReapUploadIntentsJob {
    storage: Arc<StorageState>,
    audit: SharedAudit,
}

impl ReapUploadIntentsJob {
    pub fn new(storage: Arc<StorageState>, audit: SharedAudit) -> Self {
        Self { storage, audit }
    }
}

impl JobHandler for ReapUploadIntentsJob {
    fn invoke<'a>(&'a self, _ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move {
            let report = reap_expired_intents(&self.storage)
                .await
                .map_err(|error| JobError::Message(format!("reap upload intents: {error}")))?;
            append_audit(
                &*self.audit,
                Some("system"),
                "storage.files",
                None,
                "reaper",
                None,
                Some(json!({
                    "purged_intents": report.intents,
                    "objects_deleted": report.objects_deleted,
                    "object_errors": report.object_errors,
                })),
            )
            .await
            .map_err(|error| JobError::Message(format!("reap audit: {error}")))?;
            Ok(json!({
                "purged_intents": report.intents,
                "objects_deleted": report.objects_deleted,
                "object_errors": report.object_errors,
            }))
        })
    }
}

pub struct PurgeDeletedFilesJob {
    storage: Arc<StorageState>,
    audit: SharedAudit,
}

impl PurgeDeletedFilesJob {
    pub fn new(storage: Arc<StorageState>, audit: SharedAudit) -> Self {
        Self { storage, audit }
    }
}

impl JobHandler for PurgeDeletedFilesJob {
    fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move {
            let older_than_secs = ctx
                .payload
                .get("older_than_secs")
                .and_then(|value| value.as_u64())
                .unwrap_or(DEFAULT_TRASH_AGE_SECS);
            let limit = ctx
                .payload
                .get("limit")
                .and_then(|value| value.as_u64())
                .unwrap_or(DEFAULT_PURGE_LIMIT)
                .clamp(1, 1000);
            let result = purge_deleted_files(&self.storage, older_than_secs, limit)
                .await
                .map_err(|error| JobError::Message(format!("purge deleted files: {error}")))?;
            append_audit(
                &*self.audit,
                Some("system"),
                "storage.files",
                None,
                "purge",
                None,
                Some(result.clone()),
            )
            .await
            .map_err(|error| JobError::Message(format!("purge audit: {error}")))?;
            Ok(result)
        })
    }
}
