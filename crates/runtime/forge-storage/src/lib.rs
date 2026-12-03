//! Object storage orchestration (Plan 06 Task 8).
//!
//! Re-exports stable contract types and provides memory/local adapters,
//! upload policy, signed URL helpers, and a virus-scan adapter boundary.

mod object;
mod signed_url;

use forge_contracts::storage::{
    ObjectKey, ObjectMetadata, ObjectStore, ObjectStoreError, ObjectStoreResult, PutObject,
    SignDownloadRequest, SignUploadRequest, SignedDownload, SignedUpload,
};
use std::sync::Arc;
use std::time::Duration;

pub use forge_contracts::storage::{
    now_unix_ms, ObjectStoreError as StorageError, ObjectStoreFuture,
    PutObject as PutObjectRequest, SignDownloadRequest as SignDownload,
    SignUploadRequest as SignUpload,
};
pub use object::{LocalObjectStore, MemoryObjectStore};
pub use signed_url::{sign_download_token, verify_token, TokenClaims};

/// Build an already-expired download token (tests / negative paths).
pub fn expired_download_token(signing_key: &[u8], object_key: &str) -> String {
    sign_download_token(signing_key, object_key, 1)
}

/// Upload policy enforced before bytes hit the store.
#[derive(Debug, Clone)]
pub struct UploadPolicy {
    pub max_bytes: u64,
    pub allowed_exts: Vec<String>,
    pub key_prefix: String,
}

impl Default for UploadPolicy {
    fn default() -> Self {
        Self {
            max_bytes: 10 * 1024 * 1024,
            allowed_exts: vec![
                "png".into(),
                "jpg".into(),
                "jpeg".into(),
                "gif".into(),
                "webp".into(),
                "pdf".into(),
                "txt".into(),
                "csv".into(),
                "json".into(),
                "zip".into(),
            ],
            key_prefix: "objects".into(),
        }
    }
}

impl UploadPolicy {
    pub fn validate_filename(&self, filename: &str, size: u64) -> ObjectStoreResult<String> {
        if size == 0 {
            return Err(ObjectStoreError::Invalid("empty file".into()));
        }
        if size > self.max_bytes {
            return Err(ObjectStoreError::TooLarge {
                max: self.max_bytes,
            });
        }
        let ext = std::path::Path::new(filename)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .ok_or_else(|| ObjectStoreError::Invalid("file has no extension".into()))?;
        if !self.allowed_exts.iter().any(|a| a == &ext) {
            return Err(ObjectStoreError::ExtensionDenied(ext));
        }
        Ok(ext)
    }

    pub fn new_key(&self, filename: &str, size: u64) -> ObjectStoreResult<ObjectKey> {
        let ext = self.validate_filename(filename, size)?;
        Ok(ObjectKey::generate(&self.key_prefix, &ext))
    }
}

/// Optional virus-scan boundary. Implementations are adapters; none are bundled.
pub trait VirusScanner: Send + Sync {
    fn scan<'a>(
        &'a self,
        bytes: &'a [u8],
        content_type: &'a str,
    ) -> forge_contracts::storage::ObjectStoreFuture<'a, ()>;
}

/// No-op scanner used when scanning is disabled.
pub struct NoopVirusScanner;

impl VirusScanner for NoopVirusScanner {
    fn scan<'a>(
        &'a self,
        _bytes: &'a [u8],
        _content_type: &'a str,
    ) -> forge_contracts::storage::ObjectStoreFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

/// Authorization gate consulted when issuing signed URLs.
pub trait StorageAuthorizer: Send + Sync {
    fn can_upload(&self, actor_id: &str) -> bool;
    fn can_download(&self, actor_id: &str, key: &ObjectKey) -> bool;
}

/// Orchestrates policy + authz + store + optional scan.
pub struct StorageService<S, A, V> {
    pub store: Arc<S>,
    pub policy: UploadPolicy,
    pub authz: A,
    pub scanner: V,
}

impl<S, A, V> StorageService<S, A, V>
where
    S: ObjectStore,
    A: StorageAuthorizer,
    V: VirusScanner,
{
    pub async fn upload(
        &self,
        actor_id: &str,
        filename: &str,
        content_type: &str,
        bytes: Vec<u8>,
    ) -> ObjectStoreResult<ObjectMetadata> {
        if !self.authz.can_upload(actor_id) {
            return Err(ObjectStoreError::Forbidden("upload_denied"));
        }
        let key = self.policy.new_key(filename, bytes.len() as u64)?;
        self.scanner.scan(&bytes, content_type).await?;
        self.store
            .put(PutObject {
                key,
                bytes,
                content_type: content_type.into(),
            })
            .await
    }

    pub async fn issue_upload_url(
        &self,
        actor_id: &str,
        filename: &str,
        content_type: &str,
        size_hint: u64,
        ttl: Duration,
    ) -> ObjectStoreResult<SignedUpload> {
        if !self.authz.can_upload(actor_id) {
            return Err(ObjectStoreError::Forbidden("upload_denied"));
        }
        let key = self.policy.new_key(filename, size_hint)?;
        self.store
            .sign_upload(SignUploadRequest {
                key,
                content_type: content_type.into(),
                max_bytes: self.policy.max_bytes,
                ttl,
            })
            .await
    }

    pub async fn issue_download_url(
        &self,
        actor_id: &str,
        key: &ObjectKey,
        sensitive: bool,
        ttl: Duration,
    ) -> ObjectStoreResult<SignedDownload> {
        if !self.authz.can_download(actor_id, key) {
            return Err(ObjectStoreError::Forbidden("download_denied"));
        }
        self.store
            .sign_download(SignDownloadRequest {
                key: key.clone(),
                ttl,
                sensitive,
            })
            .await
    }
}

/// Permissive authorizer for unit tests.
pub struct AllowAllAuthorizer;

impl StorageAuthorizer for AllowAllAuthorizer {
    fn can_upload(&self, _actor_id: &str) -> bool {
        true
    }

    fn can_download(&self, _actor_id: &str, _key: &ObjectKey) -> bool {
        true
    }
}

/// Deny-all authorizer for negative tests.
pub struct DenyAllAuthorizer;

impl StorageAuthorizer for DenyAllAuthorizer {
    fn can_upload(&self, _actor_id: &str) -> bool {
        false
    }

    fn can_download(&self, _actor_id: &str, _key: &ObjectKey) -> bool {
        false
    }
}
