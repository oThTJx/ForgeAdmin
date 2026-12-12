//! File metadata contract, storage config, and validation helpers.
//!
//! Object bytes may be backed by [`forge_contracts::storage::ObjectStore`]
//! (`forge-storage` / `forge-storage-s3`). This module remains the Admin
//! metadata catalog and upload policy surface used by capability routes.

use crate::policy_store::UploadPolicyStore;
use crate::EffectiveUploadPolicy;
use crate::FileFormat;
use forge_contracts::storage::ObjectBackendRef;
use forge_storage::ObjectStoreRegistry;
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileRecord {
    pub id: String,
    /// Original filename supplied by the uploader.
    pub name: String,
    /// Unique on-disk name (`<uuid>.<ext>`); never derived from user input.
    pub stored_name: String,
    pub size: u64,
    pub content_type: Option<String>,
    pub sha256: String,
    pub uploaded_by: Option<String>,
    pub storage_provider: String,
    pub storage_fingerprint: String,
    pub created_at_unix: u64,
    pub format: Option<FileFormat>,
    pub policy_key: Option<String>,
    pub policy_revision: Option<u64>,
    pub image_width: Option<u32>,
    pub image_height: Option<u32>,
    pub image_pixels: Option<u64>,
    pub tenant_id: String,
    pub deleted_at_unix: Option<u64>,
}

impl FileRecord {
    pub fn backend(&self) -> ObjectBackendRef {
        ObjectBackendRef {
            provider: self.storage_provider.clone(),
            fingerprint: self.storage_fingerprint.clone(),
        }
    }
}

/// How bytes reach object storage for an upload intent.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UploadDelivery {
    ApiProxy,
    Direct,
}

/// Pending direct-upload reservation. Object keys are server-generated.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UploadIntentPhase {
    Pending,
    Uploading,
    Uploaded,
    Completed,
    Expired,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileUploadIntent {
    pub id: String,
    pub object_key: String,
    pub filename: String,
    pub content_type: String,
    pub expected_size: u64,
    pub expected_sha256: Option<String>,
    pub uploaded_by: String,
    pub tenant_id: String,
    pub delivery: UploadDelivery,
    pub file_id: Option<String>,
    pub storage_provider: String,
    pub storage_fingerprint: String,
    pub expires_at_unix: u64,
    pub completed_at_unix: Option<u64>,
    pub cleanup_attempted_at_unix: Option<u64>,
    pub cleanup_error: Option<String>,
    pub policy: EffectiveUploadPolicy,
    pub phase: UploadIntentPhase,
    pub upload_lease_until_unix: Option<u64>,
    pub uploaded_at_unix: Option<u64>,
}

impl FileUploadIntent {
    pub fn backend(&self) -> ObjectBackendRef {
        ObjectBackendRef {
            provider: self.storage_provider.clone(),
            fingerprint: self.storage_fingerprint.clone(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct FileListQuery {
    pub tenant_id: Option<String>,
    pub owner_id: Option<String>,
    pub search: Option<String>,
    pub limit: u64,
    pub offset: u64,
}

#[derive(Debug, Clone)]
pub struct FilePage {
    pub rows: Vec<FileRecord>,
    pub total: u64,
}

/// Result of a one-shot intent completion; `AlreadyCompleted` is not an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompleteOutcome {
    Completed,
    AlreadyCompleted,
    QuotaExceeded { used: u64, size: u64, quota: u64 },
}

pub type FileResult<T> = Result<T, String>;
pub type FileFuture<'a, T> = Pin<Box<dyn Future<Output = FileResult<T>> + Send + 'a>>;

pub trait FileStore: Send + Sync {
    fn list(&self, query: FileListQuery) -> FileFuture<'_, FilePage>;
    fn insert(&self, record: FileRecord) -> FileFuture<'_, ()>;
    fn get(&self, id: String) -> FileFuture<'_, Option<FileRecord>>;
    fn delete(&self, id: String) -> FileFuture<'_, ()>;
    fn mark_deleted(&self, id: String, deleted_at_unix: u64) -> FileFuture<'_, bool>;
    fn list_deleted_before(
        &self,
        before_unix: u64,
        limit: u64,
    ) -> FileFuture<'_, Vec<FileRecord>>;
    fn purge_file(&self, id: String) -> FileFuture<'_, ()>;
    fn create_upload_intent(&self, intent: FileUploadIntent) -> FileFuture<'_, ()>;
    fn get_upload_intent(&self, id: String) -> FileFuture<'_, Option<FileUploadIntent>>;
    fn delete_upload_intent(&self, id: String) -> FileFuture<'_, ()>;
    fn claim_upload_intent(
        &self,
        id: String,
        now_unix: u64,
        lease_until_unix: u64,
    ) -> FileFuture<'_, FileUploadIntent>;
    fn mark_upload_intent_uploaded(&self, id: String, uploaded_at_unix: u64) -> FileFuture<'_, ()>;
    fn release_upload_claim(&self, id: String) -> FileFuture<'_, ()>;
    fn complete_upload_intent(
        &self,
        id: String,
        record: FileRecord,
        quota_bytes_per_owner: u64,
    ) -> FileFuture<'_, CompleteOutcome>;

    /// Sum of active file sizes for an owner within a tenant (quota accounting).
    fn owner_usage_bytes(
        &self,
        tenant_id: Option<String>,
        owner_id: String,
    ) -> FileFuture<'_, u64>;

    /// Claim expired intents for cleanup without dropping the cleanup trail.
    fn claim_expired_intents(
        &self,
        now_unix: u64,
        retry_before_unix: u64,
    ) -> FileFuture<'_, Vec<FileUploadIntent>>;
    fn record_intent_cleanup_error(&self, id: String, error: String) -> FileFuture<'_, ()>;
}

#[derive(Debug, Clone)]
pub struct StorageConfig {
    /// Deployment envelope; business upload limits live in the upload boundary.
    pub absolute_max_upload_bytes: u64,
    /// Deployment envelope for image decompression safety.
    pub absolute_max_image_pixels: u64,
}

impl StorageConfig {
    pub fn from_env() -> Result<Self, String> {
        let absolute_max_upload_bytes =
            positive_env_u64("FORGE_STORAGE_ABSOLUTE_MAX_UPLOAD_BYTES", 512 * 1024 * 1024)?;
        let absolute_max_image_pixels =
            positive_env_u64("FORGE_STORAGE_ABSOLUTE_MAX_IMAGE_PIXELS", 64_000_000)?;
        Ok(Self {
            absolute_max_upload_bytes,
            absolute_max_image_pixels,
        })
    }
}

fn positive_env_u64(name: &str, default: u64) -> Result<u64, String> {
    let Some(raw) = std::env::var(name).ok() else {
        return Ok(default);
    };
    let value = raw
        .trim()
        .parse::<u64>()
        .map_err(|_| format!("{name} must be a positive integer"))?;
    if value == 0 {
        return Err(format!("{name} must be > 0"));
    }
    Ok(value)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

#[derive(Clone)]
pub struct StorageState {
    config: Arc<StorageConfig>,
    store: Arc<dyn FileStore>,
    policy_store: Arc<dyn UploadPolicyStore>,
    registry: Arc<ObjectStoreRegistry>,
    upload_signing_key: Arc<Vec<u8>>,
}

impl StorageState {
    pub fn new(
        config: StorageConfig,
        metadata: Arc<dyn FileStore>,
        policy_store: Arc<dyn UploadPolicyStore>,
        registry: Arc<ObjectStoreRegistry>,
        upload_signing_key: Vec<u8>,
    ) -> Self {
        Self {
            config: Arc::new(config),
            store: metadata,
            policy_store,
            registry,
            upload_signing_key: Arc::new(upload_signing_key),
        }
    }

    pub fn config(&self) -> &StorageConfig {
        &self.config
    }

    pub fn store(&self) -> &Arc<dyn FileStore> {
        &self.store
    }

    pub fn policy_store(&self) -> &Arc<dyn UploadPolicyStore> {
        &self.policy_store
    }

    pub fn registry(&self) -> &Arc<ObjectStoreRegistry> {
        &self.registry
    }

    pub fn upload_signing_key(&self) -> &[u8] {
        self.upload_signing_key.as_slice()
    }
}

#[derive(Default)]
struct MemoryInner {
    files: Vec<FileRecord>,
    intents: Vec<FileUploadIntent>,
}

/// In-process metadata store for examples / unit tests (not durable).
#[derive(Clone, Default)]
pub struct MemoryFileStore {
    inner: Arc<Mutex<MemoryInner>>,
}

impl MemoryFileStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn shared() -> Arc<Self> {
        Arc::new(Self::new())
    }
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl FileStore for MemoryFileStore {
    fn list(&self, query: FileListQuery) -> FileFuture<'_, FilePage> {
        Box::pin(async move {
            let guard = self.inner.lock().expect("poison");
            let mut rows: Vec<FileRecord> = guard
                .files
                .iter()
                .filter(|row| row.deleted_at_unix.is_none())
                .filter(|row| {
                    query
                        .tenant_id
                        .as_deref()
                        .map(|tenant| row.tenant_id == tenant)
                        .unwrap_or(true)
                })
                .filter(|row| {
                    query
                        .owner_id
                        .as_deref()
                        .map(|owner| row.uploaded_by.as_deref() == Some(owner))
                        .unwrap_or(true)
                })
                .filter(|row| {
                    query
                        .search
                        .as_deref()
                        .map(|needle| {
                            row.name
                                .to_ascii_lowercase()
                                .contains(&needle.to_ascii_lowercase())
                        })
                        .unwrap_or(true)
                })
                .cloned()
                .collect();
            rows.sort_by(|a, b| {
                b.created_at_unix
                    .cmp(&a.created_at_unix)
                    .then_with(|| a.id.cmp(&b.id))
            });
            let total = rows.len() as u64;
            let offset = query.offset as usize;
            let limit = query.limit as usize;
            let rows = rows.into_iter().skip(offset).take(limit).collect();
            Ok(FilePage { rows, total })
        })
    }

    fn insert(&self, record: FileRecord) -> FileFuture<'_, ()> {
        Box::pin(async move {
            self.inner.lock().expect("poison").files.push(record);
            Ok(())
        })
    }

    fn get(&self, id: String) -> FileFuture<'_, Option<FileRecord>> {
        Box::pin(async move {
            Ok(self
                .inner
                .lock()
                .expect("poison")
                .files
                .iter()
                .find(|r| r.id == id)
                .cloned())
        })
    }

    fn delete(&self, id: String) -> FileFuture<'_, ()> {
        Box::pin(async move {
            self.inner
                .lock()
                .expect("poison")
                .files
                .retain(|r| r.id != id);
            Ok(())
        })
    }

    fn mark_deleted(&self, id: String, deleted_at_unix: u64) -> FileFuture<'_, bool> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            let Some(row) = guard
                .files
                .iter_mut()
                .find(|row| row.id == id)
            else {
                return Ok(false);
            };
            row.deleted_at_unix = Some(deleted_at_unix);
            Ok(true)
        })
    }

    fn list_deleted_before(
        &self,
        before_unix: u64,
        limit: u64,
    ) -> FileFuture<'_, Vec<FileRecord>> {
        Box::pin(async move {
            let mut rows: Vec<FileRecord> = self
                .inner
                .lock()
                .expect("poison")
                .files
                .iter()
                .filter(|row| {
                    row.deleted_at_unix
                        .is_some_and(|deleted| deleted < before_unix)
                })
                .cloned()
                .collect();
            rows.sort_by(|a, b| {
                a.deleted_at_unix
                    .cmp(&b.deleted_at_unix)
                    .then_with(|| a.id.cmp(&b.id))
            });
            rows.truncate(limit as usize);
            Ok(rows)
        })
    }

    fn purge_file(&self, id: String) -> FileFuture<'_, ()> {
        self.delete(id)
    }

    fn create_upload_intent(&self, intent: FileUploadIntent) -> FileFuture<'_, ()> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            if guard.intents.iter().any(|i| i.id == intent.id) {
                return Err(format!("upload intent already exists: {}", intent.id));
            }
            guard.intents.push(intent);
            Ok(())
        })
    }

    fn get_upload_intent(&self, id: String) -> FileFuture<'_, Option<FileUploadIntent>> {
        Box::pin(async move {
            Ok(self
                .inner
                .lock()
                .expect("poison")
                .intents
                .iter()
                .find(|i| i.id == id)
                .cloned())
        })
    }

    fn claim_upload_intent(
        &self,
        id: String,
        now_unix: u64,
        lease_until_unix: u64,
    ) -> FileFuture<'_, FileUploadIntent> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            let intent = guard
                .intents
                .iter_mut()
                .find(|intent| intent.id == id)
                .ok_or_else(|| format!("upload intent not found: {id}"))?;
            match intent.phase {
                UploadIntentPhase::Uploaded => {
                    return Err(format!("upload intent already uploaded: {id}"))
                }
                UploadIntentPhase::Completed => {
                    return Err(format!("upload intent already completed: {id}"))
                }
                UploadIntentPhase::Uploading
                    if intent
                        .upload_lease_until_unix
                        .is_some_and(|lease| lease > now_unix) =>
                {
                    return Err(format!("upload intent has an active lease: {id}"))
                }
                UploadIntentPhase::Expired if now_unix > intent.expires_at_unix => {
                    return Err(format!("upload intent expired: {id}"))
                }
                UploadIntentPhase::Pending
                | UploadIntentPhase::Uploading
                | UploadIntentPhase::Expired => {}
            }
            if now_unix > intent.expires_at_unix {
                return Err(format!("upload intent expired: {id}"));
            }
            intent.phase = UploadIntentPhase::Uploading;
            intent.upload_lease_until_unix = Some(lease_until_unix);
            intent.uploaded_at_unix = None;
            Ok(intent.clone())
        })
    }

    fn mark_upload_intent_uploaded(&self, id: String, uploaded_at_unix: u64) -> FileFuture<'_, ()> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            let intent = guard
                .intents
                .iter_mut()
                .find(|intent| intent.id == id)
                .ok_or_else(|| format!("upload intent not found: {id}"))?;
            if intent.phase != UploadIntentPhase::Uploading {
                return Err(format!("upload intent is not uploading: {id}"));
            }
            intent.phase = UploadIntentPhase::Uploaded;
            intent.upload_lease_until_unix = None;
            intent.uploaded_at_unix = Some(uploaded_at_unix);
            Ok(())
        })
    }

    fn release_upload_claim(&self, id: String) -> FileFuture<'_, ()> {
        Box::pin(async move {
            if let Some(intent) = self
                .inner
                .lock()
                .expect("poison")
                .intents
                .iter_mut()
                .find(|intent| intent.id == id)
            {
                if intent.phase == UploadIntentPhase::Uploading {
                    intent.phase = UploadIntentPhase::Pending;
                    intent.upload_lease_until_unix = None;
                }
            }
            Ok(())
        })
    }

    fn complete_upload_intent(
        &self,
        id: String,
        record: FileRecord,
        quota_bytes_per_owner: u64,
    ) -> FileFuture<'_, CompleteOutcome> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            let idx = match guard.intents.iter().position(|i| i.id == id) {
                Some(idx) => idx,
                None => return Err(format!("upload intent not found: {id}")),
            };
            if guard.intents[idx].completed_at_unix.is_some()
                || guard.intents[idx].phase == UploadIntentPhase::Completed
            {
                return Ok(CompleteOutcome::AlreadyCompleted);
            }
            let phase = guard.intents[idx].phase;
            if !matches!(
                phase,
                UploadIntentPhase::Uploaded | UploadIntentPhase::Pending
            ) {
                return Err(format!("upload intent is not ready to complete: {id}"));
            }
            if guard.files.iter().any(|f| f.id == record.id) {
                return Err(format!("file already exists: {}", record.id));
            }
            if quota_bytes_per_owner > 0 {
                if let Some(owner) = record.uploaded_by.as_deref() {
                    let used = guard
                        .files
                        .iter()
                        .filter(|file| {
                            file.deleted_at_unix.is_none()
                                && file.tenant_id == record.tenant_id
                                && file.uploaded_by.as_deref() == Some(owner)
                        })
                        .map(|file| file.size)
                        .sum::<u64>();
                    if used.saturating_add(record.size) > quota_bytes_per_owner {
                        return Ok(CompleteOutcome::QuotaExceeded {
                            used,
                            size: record.size,
                            quota: quota_bytes_per_owner,
                        });
                    }
                }
            }
            guard.intents[idx].completed_at_unix = Some(now_unix());
            guard.intents[idx].phase = UploadIntentPhase::Completed;
            guard.intents[idx].file_id = Some(record.id.clone());
            guard.files.push(record);
            Ok(CompleteOutcome::Completed)
        })
    }

    fn owner_usage_bytes(
        &self,
        tenant_id: Option<String>,
        owner_id: String,
    ) -> FileFuture<'_, u64> {
        Box::pin(async move {
            let used = self
                .inner
                .lock()
                .expect("poison")
                .files
                .iter()
                .filter(|row| {
                    row.deleted_at_unix.is_none()
                        && tenant_id
                            .as_deref()
                            .map(|tenant| row.tenant_id == tenant)
                            .unwrap_or(true)
                        && row.uploaded_by.as_deref() == Some(owner_id.as_str())
                })
                .map(|row| row.size)
                .sum();
            Ok(used)
        })
    }

    fn delete_upload_intent(&self, id: String) -> FileFuture<'_, ()> {
        Box::pin(async move {
            self.inner
                .lock()
                .expect("poison")
                .intents
                .retain(|intent| intent.id != id);
            Ok(())
        })
    }

    fn claim_expired_intents(
        &self,
        now_unix: u64,
        retry_before_unix: u64,
    ) -> FileFuture<'_, Vec<FileUploadIntent>> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            let mut claimed = Vec::new();
            for intent in &mut guard.intents {
                if intent.completed_at_unix.is_none()
                    && intent.expires_at_unix < now_unix
                    && intent
                        .cleanup_attempted_at_unix
                        .map(|attempted| attempted < retry_before_unix)
                        .unwrap_or(true)
                {
                    intent.cleanup_attempted_at_unix = Some(now_unix);
                    intent.cleanup_error = None;
                    claimed.push(intent.clone());
                }
            }
            Ok(claimed)
        })
    }

    fn record_intent_cleanup_error(&self, id: String, error: String) -> FileFuture<'_, ()> {
        Box::pin(async move {
            if let Some(intent) = self
                .inner
                .lock()
                .expect("poison")
                .intents
                .iter_mut()
                .find(|intent| intent.id == id)
            {
                intent.cleanup_error = Some(error);
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_is_stable_hex() {
        let h = sha256_hex(b"abc");
        assert_eq!(h.len(), 64);
        assert_eq!(h, sha256_hex(b"abc"));
        assert_ne!(h, sha256_hex(b"abd"));
    }

    #[tokio::test]
    async fn memory_store_roundtrip() {
        let store = MemoryFileStore::new();
        let rec = FileRecord {
            id: "f1".into(),
            name: "a.png".into(),
            stored_name: "u.png".into(),
            size: 3,
            content_type: Some("image/png".into()),
            sha256: sha256_hex(b"abc"),
            uploaded_by: Some("alice".into()),
            storage_provider: "local".into(),
            storage_fingerprint: "local:test".into(),
            created_at_unix: 1,
            format: Some(FileFormat::Png),
            policy_key: Some("default".into()),
            policy_revision: Some(1),
            image_width: Some(1),
            image_height: Some(1),
            image_pixels: Some(1),
            tenant_id: "default".into(),
            deleted_at_unix: None,
        };
        store.insert(rec.clone()).await.unwrap();
        assert_eq!(store.get("f1".into()).await.unwrap().unwrap().name, "a.png");
        store.delete("f1".into()).await.unwrap();
        assert!(store.get("f1".into()).await.unwrap().is_none());
    }
}
