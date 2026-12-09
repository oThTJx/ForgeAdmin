//! File metadata contract, storage config, and validation helpers.
//!
//! Object bytes may be backed by [`forge_contracts::storage::ObjectStore`]
//! (`forge-storage` / `forge-storage-s3`). This module remains the Admin
//! metadata catalog and upload policy surface used by capability routes.

use crate::policy_store::UploadPolicyStore;
use crate::EffectiveUploadPolicy;
use crate::FileFormat;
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
    pub uploaded_by: String,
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

pub type FileResult<T> = Result<T, String>;
pub type FileFuture<'a, T> = Pin<Box<dyn Future<Output = FileResult<T>> + Send + 'a>>;

pub trait FileStore: Send + Sync {
    fn list(&self) -> FileFuture<'_, Vec<FileRecord>>;
    fn insert(&self, record: FileRecord) -> FileFuture<'_, ()>;
    fn get(&self, id: String) -> FileFuture<'_, Option<FileRecord>>;
    fn delete(&self, id: String) -> FileFuture<'_, ()>;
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
    ) -> FileFuture<'_, ()>;

    /// Sum of stored file sizes for an owner (quota accounting).
    fn owner_usage_bytes(&self, owner_id: String) -> FileFuture<'_, u64> {
        Box::pin(async move {
            let rows = self.list().await?;
            Ok(rows
                .into_iter()
                .filter(|r| r.uploaded_by.as_deref() == Some(owner_id.as_str()))
                .map(|r| r.size)
                .sum())
        })
    }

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

/// Validate an upload and return the normalized extension.
pub fn validate_upload(
    name: &str,
    size: usize,
    allowed_extensions: &[String],
    max_bytes: usize,
) -> Result<String, String> {
    if size == 0 {
        return Err("empty file".into());
    }
    if size > max_bytes {
        return Err(format!("file exceeds {max_bytes} bytes"));
    }
    let ext = std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .ok_or_else(|| "file has no extension".to_string())?;
    if !allowed_extensions.iter().any(|a| a == &ext) {
        return Err(format!("extension .{ext} is not allowed"));
    }
    Ok(ext)
}

pub fn guess_content_type(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        "txt" => "text/plain",
        "csv" => "text/csv",
        "json" => "application/json",
        "zip" => "application/zip",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        _ => "application/octet-stream",
    }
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
    fn list(&self) -> FileFuture<'_, Vec<FileRecord>> {
        Box::pin(async move { Ok(self.inner.lock().expect("poison").files.clone()) })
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
    ) -> FileFuture<'_, ()> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            let idx = match guard.intents.iter().position(|i| i.id == id) {
                Some(idx) => idx,
                None => return Err(format!("upload intent not found: {id}")),
            };
            if guard.intents[idx].completed_at_unix.is_some()
                || guard.intents[idx].phase == UploadIntentPhase::Completed
            {
                return Err(format!("upload intent already completed: {id}"));
            }
            if guard.intents[idx].phase != UploadIntentPhase::Uploaded {
                return Err(format!("upload intent is not uploaded: {id}"));
            }
            if guard.files.iter().any(|f| f.id == record.id) {
                return Err(format!("file already exists: {}", record.id));
            }
            if quota_bytes_per_owner > 0 {
                if let Some(owner) = record.uploaded_by.as_deref() {
                    let used = guard
                        .files
                        .iter()
                        .filter(|file| file.uploaded_by.as_deref() == Some(owner))
                        .map(|file| file.size)
                        .sum::<u64>();
                    if used.saturating_add(record.size) > quota_bytes_per_owner {
                        return Err(format!(
                            "storage quota exceeded ({}+{} > {quota_bytes_per_owner})",
                            used, record.size
                        ));
                    }
                }
            }
            guard.intents[idx].completed_at_unix = Some(now_unix());
            guard.intents[idx].phase = UploadIntentPhase::Completed;
            guard.files.push(record);
            Ok(())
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

    fn exts() -> Vec<String> {
        vec!["png".into(), "pdf".into()]
    }

    #[test]
    fn validates_extension_and_size() {
        assert_eq!(validate_upload("a.PNG", 10, &exts(), 100).unwrap(), "png");
        assert!(validate_upload("a.exe", 10, &exts(), 100).is_err());
        assert!(validate_upload("noext", 10, &exts(), 100).is_err());
        assert!(validate_upload("a.png", 0, &exts(), 100).is_err());
        assert!(validate_upload("a.png", 101, &exts(), 100).is_err());
    }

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
        };
        store.insert(rec.clone()).await.unwrap();
        assert_eq!(store.get("f1".into()).await.unwrap().unwrap().name, "a.png");
        store.delete("f1".into()).await.unwrap();
        assert!(store.get("f1".into()).await.unwrap().is_none());
    }
}
