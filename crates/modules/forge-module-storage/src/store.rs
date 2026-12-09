//! File metadata contract, storage config, and validation helpers.
//!
//! Object bytes may be backed by [`forge_contracts::storage::ObjectStore`]
//! (`forge-storage` / `forge-storage-s3`). This module remains the Admin
//! metadata catalog and upload policy surface used by capability routes.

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
}

/// Pending direct-upload reservation. Object keys are server-generated.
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
    pub max_bytes: usize,
    pub allowed_exts: Vec<String>,
    /// TTL for direct-upload intents (`FORGE_UPLOAD_INTENT_TTL_SECS`, default 900).
    pub upload_intent_ttl_secs: u64,
    /// Per-owner byte quota (`FORGE_STORAGE_QUOTA_BYTES`). `0` = unlimited.
    pub quota_bytes_per_owner: u64,
}

impl StorageConfig {
    pub fn from_env() -> Self {
        let max_bytes = std::env::var("FORGE_MAX_UPLOAD_BYTES")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(10 * 1024 * 1024);
        let allowed_exts = std::env::var("FORGE_UPLOAD_EXTS")
            .ok()
            .map(|s| {
                s.split(',')
                    .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
                    .filter(|e| !e.is_empty())
                    .collect()
            })
            .unwrap_or_else(default_exts);
        let upload_intent_ttl_secs = std::env::var("FORGE_UPLOAD_INTENT_TTL_SECS")
            .ok()
            .and_then(|s| s.parse().ok())
            .filter(|n| *n > 0)
            .unwrap_or(900);
        let quota_bytes_per_owner = std::env::var("FORGE_STORAGE_QUOTA_BYTES")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        Self {
            max_bytes,
            allowed_exts,
            upload_intent_ttl_secs,
            quota_bytes_per_owner,
        }
    }
}

fn default_exts() -> Vec<String> {
    [
        "png", "jpg", "jpeg", "gif", "webp", "pdf", "txt", "csv", "json", "zip", "doc", "docx",
        "xls", "xlsx", "ppt", "pptx",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// Validate an upload and return the normalized extension.
pub fn validate_upload(
    name: &str,
    size: usize,
    allowed_exts: &[String],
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
    if !allowed_exts.iter().any(|a| a == &ext) {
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
    registry: Arc<ObjectStoreRegistry>,
    upload_signing_key: Arc<Vec<u8>>,
}

impl StorageState {
    pub fn new(
        config: StorageConfig,
        metadata: Arc<dyn FileStore>,
        registry: Arc<ObjectStoreRegistry>,
        upload_signing_key: Vec<u8>,
    ) -> Self {
        Self {
            config: Arc::new(config),
            store: metadata,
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
            if guard.intents[idx].completed_at_unix.is_some() {
                return Err(format!("upload intent already completed: {id}"));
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
        };
        store.insert(rec.clone()).await.unwrap();
        assert_eq!(store.get("f1".into()).await.unwrap().unwrap().name, "a.png");
        store.delete("f1".into()).await.unwrap();
        assert!(store.get("f1".into()).await.unwrap().is_none());
    }
}
