//! Stable object-storage contracts.
//!
//! Metadata and bytes are separate concerns. Keys are server-generated.
//! Remote modules and Admin capability modules consume these types; they do
//! not redefine them.

use bytes::Bytes;
use futures_util::Stream;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::time::{Duration, SystemTime};
use thiserror::Error;

pub type ObjectStoreFuture<'a, T> = Pin<Box<dyn Future<Output = ObjectStoreResult<T>> + Send + 'a>>;
pub type ObjectStoreResult<T> = Result<T, ObjectStoreError>;
pub type ObjectByteStream = Pin<Box<dyn Stream<Item = ObjectStoreResult<Bytes>> + Send + 'static>>;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ObjectStoreError {
    #[error("object not found: {0}")]
    NotFound(String),
    #[error("forbidden: {0}")]
    Forbidden(String),
    #[error("rate limited: {0}")]
    RateLimited(String),
    #[error("storage unavailable: {0}")]
    Unavailable(String),
    #[error("invalid request: {0}")]
    Invalid(String),
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("unsupported operation: {0}")]
    Unsupported(String),
    #[error("payload too large (max {max} bytes)")]
    TooLarge { max: u64 },
    #[error("extension not allowed: {0}")]
    ExtensionDenied(String),
    #[error("content type mismatch")]
    ContentTypeMismatch,
    #[error("signed URL expired")]
    Expired,
    #[error("storage backend error: {0}")]
    Backend(String),
}

/// Server-owned object key. Never accept raw user filenames as keys.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ObjectKey(String);

impl ObjectKey {
    pub fn new(raw: impl Into<String>) -> Result<Self, ObjectStoreError> {
        let raw = raw.into();
        if raw.is_empty()
            || raw.contains("..")
            || raw.starts_with('/')
            || raw.contains('\\')
            || raw.contains('\0')
        {
            return Err(ObjectStoreError::Invalid("unsafe object key".into()));
        }
        Ok(Self(raw))
    }

    /// Generate a non-user-controlled key: `{prefix}/{uuid}.{ext}`.
    pub fn generate(prefix: &str, ext: &str) -> Self {
        let id = uuid::Uuid::new_v4();
        let ext = ext.trim_start_matches('.').to_ascii_lowercase();
        let prefix = prefix.trim_matches('/');
        Self(format!("{prefix}/{id}.{ext}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ObjectKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectMetadata {
    pub key: ObjectKey,
    pub size: u64,
    pub content_type: String,
    pub sha256: String,
    pub created_at_unix_ms: u64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tags: BTreeMap<String, String>,
}

impl ObjectMetadata {
    pub fn from_bytes(
        key: &ObjectKey,
        bytes: impl AsRef<[u8]>,
        content_type: impl Into<String>,
    ) -> Self {
        let bytes = bytes.as_ref();
        Self {
            key: key.clone(),
            size: bytes.len() as u64,
            content_type: content_type.into(),
            sha256: hex::encode(Sha256::digest(bytes)),
            created_at_unix_ms: now_unix_ms(),
            tags: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UploadDelivery {
    Direct,
    ApiProxy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedUpload {
    pub key: ObjectKey,
    pub delivery: UploadDelivery,
    pub url: String,
    pub expires_at_unix_ms: u64,
    pub content_type: String,
    pub max_bytes: u64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct PutObject {
    pub key: ObjectKey,
    pub bytes: Bytes,
    pub content_type: String,
}

#[derive(Debug, Clone)]
pub struct SignUploadRequest {
    pub intent_id: String,
    pub key: ObjectKey,
    pub content_type: String,
    pub max_bytes: u64,
    pub ttl: Duration,
}

pub struct ObjectRead {
    pub metadata: ObjectMetadata,
    pub body: ObjectByteStream,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectBackendRef {
    pub provider: String,
    pub fingerprint: String,
}

#[derive(Clone)]
pub struct ActiveObjectStore {
    pub backend: ObjectBackendRef,
    pub store: std::sync::Arc<dyn ObjectStore>,
}

/// Stable object store port. Adapters live outside this crate.
pub trait ObjectStore: Send + Sync {
    fn put<'a>(&'a self, object: PutObject) -> ObjectStoreFuture<'a, ObjectMetadata>;
    fn put_stream<'a>(
        &'a self,
        key: ObjectKey,
        content_type: String,
        max_bytes: u64,
        body: ObjectByteStream,
    ) -> ObjectStoreFuture<'a, ObjectMetadata>;
    fn open<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ObjectRead>;
    fn head<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ObjectMetadata>;
    fn delete<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ()>;
    fn sign_upload<'a>(&'a self, req: SignUploadRequest) -> ObjectStoreFuture<'a, SignedUpload> {
        Box::pin(async move {
            Err(ObjectStoreError::Unsupported(format!(
                "upload signing is not supported for {}",
                req.key
            )))
        })
    }
}

pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
