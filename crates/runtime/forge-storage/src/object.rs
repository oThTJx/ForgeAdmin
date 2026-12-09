//! Memory and local filesystem object stores.

use crate::opendal::{map_opendal_error, OpendalObjectStore};
use crate::signed_url::sign_upload_token;
use forge_contracts::storage::{
    now_unix_ms, ObjectBackendRef, ObjectByteStream, ObjectKey, ObjectMetadata, ObjectRead,
    ObjectStore, ObjectStoreError, ObjectStoreFuture, PutObject, SignUploadRequest, SignedUpload,
    UploadDelivery,
};
use futures_util::StreamExt;
use opendal::Operator;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Mutex;

/// In-memory object store for unit tests and isolated runtime probes.
pub struct MemoryObjectStore {
    inner: Mutex<HashMap<String, (ObjectMetadata, bytes::Bytes)>>,
}

impl MemoryObjectStore {
    pub fn new(_signing_key: impl Into<Vec<u8>>) -> Self {
        Self {
            inner: Mutex::new(HashMap::new()),
        }
    }
}

impl ObjectStore for MemoryObjectStore {
    fn put<'a>(&'a self, object: PutObject) -> ObjectStoreFuture<'a, ObjectMetadata> {
        Box::pin(async move {
            let metadata =
                ObjectMetadata::from_bytes(&object.key, object.bytes.as_ref(), object.content_type);
            self.inner.lock().expect("poison").insert(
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
        body: ObjectByteStream,
    ) -> ObjectStoreFuture<'a, ObjectMetadata> {
        Box::pin(async move {
            let mut bytes = Vec::new();
            let mut body = body;
            while let Some(chunk) = body.next().await {
                let chunk = chunk?;
                if bytes.len().saturating_add(chunk.len()) as u64 > max_bytes {
                    return Err(ObjectStoreError::TooLarge { max: max_bytes });
                }
                bytes.extend_from_slice(&chunk);
            }
            if bytes.is_empty() {
                return Err(ObjectStoreError::Invalid("empty stream".into()));
            }
            let bytes = bytes::Bytes::from(bytes);
            let metadata = ObjectMetadata::from_bytes(&key, bytes.as_ref(), content_type);
            self.inner
                .lock()
                .expect("poison")
                .insert(key.as_str().to_string(), (metadata.clone(), bytes));
            Ok(metadata)
        })
    }

    fn open<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ObjectRead> {
        Box::pin(async move {
            let (metadata, bytes) = self
                .inner
                .lock()
                .expect("poison")
                .get(key.as_str())
                .cloned()
                .ok_or_else(|| ObjectStoreError::NotFound(key.to_string()))?;
            let body = Box::pin(futures_util::stream::once(async move { Ok(bytes) }));
            Ok(ObjectRead { metadata, body })
        })
    }

    fn head<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ObjectMetadata> {
        Box::pin(async move {
            self.inner
                .lock()
                .expect("poison")
                .get(key.as_str())
                .map(|(metadata, _)| metadata.clone())
                .ok_or_else(|| ObjectStoreError::NotFound(key.to_string()))
        })
    }

    fn delete<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ()> {
        Box::pin(async move {
            self.inner
                .lock()
                .expect("poison")
                .remove(key.as_str())
                .map(|_| ())
                .ok_or_else(|| ObjectStoreError::NotFound(key.to_string()))
        })
    }
}

/// Local filesystem object store backed by OpenDAL FS.
pub struct LocalObjectStore {
    inner: OpendalObjectStore,
    signing_key: Vec<u8>,
    root: PathBuf,
}

impl LocalObjectStore {
    pub fn new(root: PathBuf, signing_key: impl Into<Vec<u8>>) -> Result<Self, ObjectStoreError> {
        std::fs::create_dir_all(&root).map_err(|error| {
            ObjectStoreError::Backend(format!("create local storage root: {error}"))
        })?;
        let root = root
            .canonicalize()
            .map_err(|error| ObjectStoreError::Backend(format!("canonicalize root: {error}")))?;
        let operator =
            Operator::new(opendal::services::Fs::default().root(&root.to_string_lossy()))
                .map_err(map_opendal_error)?
                .finish();
        let backend = ObjectBackendRef {
            provider: "local".into(),
            fingerprint: format!("local:{}", root.to_string_lossy()),
        };
        Ok(Self {
            inner: OpendalObjectStore::new(operator, backend),
            signing_key: signing_key.into(),
            root,
        })
    }

    pub fn backend_ref(&self) -> &ObjectBackendRef {
        self.inner.backend_ref()
    }

    fn metadata_path(&self, key: &ObjectKey) -> PathBuf {
        let digest = hex::encode(Sha256::digest(key.as_str().as_bytes()));
        self.root.join(".forge-meta").join(format!("{digest}.json"))
    }

    async fn write_metadata(&self, metadata: &ObjectMetadata) -> Result<(), ObjectStoreError> {
        let path = self.metadata_path(&metadata.key);
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|error| ObjectStoreError::Backend(error.to_string()))?;
        }
        let bytes = serde_json::to_vec(metadata)
            .map_err(|error| ObjectStoreError::Backend(error.to_string()))?;
        tokio::fs::write(path, bytes)
            .await
            .map_err(|error| ObjectStoreError::Backend(error.to_string()))
    }

    async fn read_metadata(&self, key: &ObjectKey) -> Option<ObjectMetadata> {
        let raw = tokio::fs::read(self.metadata_path(key)).await.ok()?;
        serde_json::from_slice(&raw).ok()
    }

    async fn remove_metadata(&self, key: &ObjectKey) {
        let _ = tokio::fs::remove_file(self.metadata_path(key)).await;
    }
}

impl ObjectStore for LocalObjectStore {
    fn put<'a>(&'a self, object: PutObject) -> ObjectStoreFuture<'a, ObjectMetadata> {
        Box::pin(async move {
            let metadata = self.inner.put(object).await?;
            if let Err(error) = self.write_metadata(&metadata).await {
                let _ = self.inner.delete(&metadata.key).await;
                return Err(error);
            }
            Ok(metadata)
        })
    }

    fn put_stream<'a>(
        &'a self,
        key: ObjectKey,
        content_type: String,
        max_bytes: u64,
        body: ObjectByteStream,
    ) -> ObjectStoreFuture<'a, ObjectMetadata> {
        Box::pin(async move {
            let metadata = self
                .inner
                .put_stream(key, content_type, max_bytes, body)
                .await?;
            if let Err(error) = self.write_metadata(&metadata).await {
                let _ = self.inner.delete(&metadata.key).await;
                return Err(error);
            }
            Ok(metadata)
        })
    }

    fn open<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ObjectRead> {
        Box::pin(async move {
            let mut read = self.inner.open(key).await?;
            if let Some(metadata) = self.read_metadata(key).await {
                read.metadata = metadata;
            }
            Ok(read)
        })
    }

    fn head<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ObjectMetadata> {
        Box::pin(async move {
            if let Some(metadata) = self.read_metadata(key).await {
                return Ok(metadata);
            }
            self.inner.head(key).await
        })
    }

    fn delete<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ()> {
        Box::pin(async move {
            let result = self.inner.delete(key).await;
            self.remove_metadata(key).await;
            result
        })
    }

    fn sign_upload<'a>(&'a self, req: SignUploadRequest) -> ObjectStoreFuture<'a, SignedUpload> {
        Box::pin(async move {
            if req.ttl.is_zero() {
                return Err(ObjectStoreError::Invalid(
                    "upload ttl must be greater than zero".into(),
                ));
            }
            let expires = now_unix_ms().saturating_add(req.ttl.as_millis() as u64);
            let token = sign_upload_token(
                &self.signing_key,
                &req.intent_id,
                req.key.as_str(),
                &req.content_type,
                req.max_bytes,
                expires,
            );
            Ok(SignedUpload {
                key: req.key,
                delivery: UploadDelivery::ApiProxy,
                url: format!("/files/upload?token={token}"),
                expires_at_unix_ms: expires,
                content_type: req.content_type.clone(),
                max_bytes: req.max_bytes,
                headers: BTreeMap::from([("content-type".into(), req.content_type)]),
            })
        })
    }
}
