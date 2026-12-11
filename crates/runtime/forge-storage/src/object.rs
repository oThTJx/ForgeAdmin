//! Memory and local filesystem object stores.

use crate::opendal::{map_opendal_error, OpendalObjectStore};
use forge_contracts::storage::{
    ObjectBackendRef, ObjectByteStream, ObjectKey, ObjectMetadata, ObjectRead, ObjectStore,
    ObjectStoreError, ObjectStoreFuture, PutObject,
};
use futures_util::StreamExt;
use opendal::Operator;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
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

    fn open_range<'a>(
        &'a self,
        key: &'a ObjectKey,
        start: u64,
        end_inclusive: u64,
    ) -> ObjectStoreFuture<'a, ObjectRead> {
        Box::pin(async move {
            if start > end_inclusive {
                return Err(ObjectStoreError::Invalid(
                    "open_range start must be <= end".into(),
                ));
            }
            let (mut metadata, bytes) = self
                .inner
                .lock()
                .expect("poison")
                .get(key.as_str())
                .cloned()
                .ok_or_else(|| ObjectStoreError::NotFound(key.to_string()))?;
            let len = bytes.len() as u64;
            if end_inclusive >= len {
                return Err(ObjectStoreError::Invalid(format!(
                    "open_range end {end_inclusive} out of bounds for size {len}"
                )));
            }
            let start_usize = start as usize;
            let end_usize = end_inclusive as usize;
            let slice = bytes.slice(start_usize..=end_usize);
            metadata.size = slice.len() as u64;
            let body = Box::pin(futures_util::stream::once(async move { Ok(slice) }));
            Ok(ObjectRead { metadata, body })
        })
    }
}

/// Local filesystem object store backed by OpenDAL FS.
pub struct LocalObjectStore {
    inner: OpendalObjectStore,
    root: PathBuf,
}

impl LocalObjectStore {
    pub fn new(root: PathBuf) -> Result<Self, ObjectStoreError> {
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
            fingerprint: format!(
                "local:{}",
                hex::encode(Sha256::digest(root.to_string_lossy().as_bytes()))
            ),
        };
        Ok(Self {
            inner: OpendalObjectStore::new(operator, backend),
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
            if result.is_ok() {
                self.remove_metadata(key).await;
            }
            result
        })
    }

    fn open_range<'a>(
        &'a self,
        key: &'a ObjectKey,
        start: u64,
        end_inclusive: u64,
    ) -> ObjectStoreFuture<'a, ObjectRead> {
        Box::pin(async move {
            let mut read = self.inner.open_range(key, start, end_inclusive).await?;
            if let Some(metadata) = self.read_metadata(key).await {
                let mut ranged = metadata;
                ranged.size = end_inclusive.saturating_sub(start).saturating_add(1);
                read.metadata = ranged;
            }
            Ok(read)
        })
    }
}
