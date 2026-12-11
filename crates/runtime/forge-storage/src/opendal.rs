//! Shared OpenDAL-to-contract adapter.

use forge_contracts::storage::{
    now_unix_ms, ObjectBackendRef, ObjectByteStream, ObjectKey, ObjectMetadata, ObjectRead,
    ObjectStore, ObjectStoreError, ObjectStoreFuture, PresignedUpload, PutObject,
};
use futures_util::StreamExt;
use opendal::{ErrorKind, Operator};
use std::collections::BTreeMap;
use std::time::Duration;

pub fn map_opendal_error(error: opendal::Error) -> ObjectStoreError {
    match error.kind() {
        ErrorKind::NotFound => ObjectStoreError::NotFound(error.to_string()),
        ErrorKind::PermissionDenied => ObjectStoreError::Forbidden(error.to_string()),
        ErrorKind::RateLimited => ObjectStoreError::RateLimited(error.to_string()),
        ErrorKind::ConfigInvalid => ObjectStoreError::Invalid(error.to_string()),
        ErrorKind::AlreadyExists | ErrorKind::ConditionNotMatch => {
            ObjectStoreError::Conflict(error.to_string())
        }
        ErrorKind::Unsupported => ObjectStoreError::Unsupported(error.to_string()),
        ErrorKind::Unexpected if error.is_temporary() => {
            ObjectStoreError::Unavailable(error.to_string())
        }
        _ => ObjectStoreError::Backend(error.to_string()),
    }
}

fn metadata_from_opendal(
    backend: &ObjectBackendRef,
    key: &ObjectKey,
    metadata: opendal::Metadata,
) -> ObjectMetadata {
    ObjectMetadata {
        key: key.clone(),
        size: metadata.content_length(),
        content_type: metadata
            .content_type()
            .unwrap_or("application/octet-stream")
            .to_string(),
        sha256: String::new(),
        created_at_unix_ms: now_unix_ms(),
        tags: std::collections::BTreeMap::from([
            ("provider".into(), backend.provider.clone()),
            ("fingerprint".into(), backend.fingerprint.clone()),
        ]),
    }
}

pub struct OpendalObjectStore {
    operator: Operator,
    backend: ObjectBackendRef,
}

impl OpendalObjectStore {
    pub fn new(operator: Operator, backend: ObjectBackendRef) -> Self {
        Self { operator, backend }
    }

    pub fn operator(&self) -> &Operator {
        &self.operator
    }

    pub fn backend_ref(&self) -> &ObjectBackendRef {
        &self.backend
    }

    async fn remove_best_effort(&self, key: &ObjectKey) {
        let _ = self.operator.delete(key.as_str()).await;
    }
}

impl ObjectStore for OpendalObjectStore {
    fn put<'a>(&'a self, object: PutObject) -> ObjectStoreFuture<'a, ObjectMetadata> {
        Box::pin(async move {
            let metadata = ObjectMetadata::from_bytes(
                &object.key,
                object.bytes.as_ref(),
                object.content_type.clone(),
            );
            self.operator
                .write_with(object.key.as_str(), object.bytes)
                .content_type(&object.content_type)
                .await
                .map_err(map_opendal_error)?;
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
            let mut writer = self
                .operator
                .writer_with(key.as_str())
                .content_type(&content_type)
                .await
                .map_err(map_opendal_error)?;
            let mut total = 0u64;
            while let Some(chunk) = body.next().await {
                let chunk = match chunk {
                    Ok(chunk) => chunk,
                    Err(error) => {
                        let _ = writer.abort().await;
                        self.remove_best_effort(&key).await;
                        return Err(error);
                    }
                };
                total = total.saturating_add(chunk.len() as u64);
                if total > max_bytes {
                    let _ = writer.abort().await;
                    self.remove_best_effort(&key).await;
                    return Err(ObjectStoreError::TooLarge { max: max_bytes });
                }
                if let Err(error) = writer.write(chunk).await {
                    let _ = writer.abort().await;
                    self.remove_best_effort(&key).await;
                    return Err(map_opendal_error(error));
                }
            }
            if total == 0 {
                let _ = writer.abort().await;
                self.remove_best_effort(&key).await;
                return Err(ObjectStoreError::Invalid("empty stream".into()));
            }
            if let Err(error) = writer.close().await {
                self.remove_best_effort(&key).await;
                return Err(map_opendal_error(error));
            }
            let stat = match self.operator.stat(key.as_str()).await {
                Ok(stat) => stat,
                Err(error) => {
                    self.remove_best_effort(&key).await;
                    return Err(map_opendal_error(error));
                }
            };
            Ok(ObjectMetadata {
                key,
                size: total,
                content_type,
                sha256: String::new(),
                created_at_unix_ms: now_unix_ms(),
                tags: std::collections::BTreeMap::from([
                    ("provider".into(), self.backend.provider.clone()),
                    ("fingerprint".into(), self.backend.fingerprint.clone()),
                    ("backend-size".into(), stat.content_length().to_string()),
                ]),
            })
        })
    }

    fn open<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ObjectRead> {
        Box::pin(async move {
            let metadata = self
                .operator
                .stat(key.as_str())
                .await
                .map_err(map_opendal_error)?;
            let reader = self
                .operator
                .reader(key.as_str())
                .await
                .map_err(map_opendal_error)?;
            let body = reader
                .into_bytes_stream(..)
                .await
                .map_err(map_opendal_error)?
                .map(|chunk| {
                    chunk.map_err(|error| {
                        ObjectStoreError::Unavailable(format!("read object body: {error}"))
                    })
                })
                .boxed();
            Ok(ObjectRead {
                metadata: metadata_from_opendal(&self.backend, key, metadata),
                body: Box::pin(body),
            })
        })
    }

    fn head<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ObjectMetadata> {
        Box::pin(async move {
            let metadata = self
                .operator
                .stat(key.as_str())
                .await
                .map_err(map_opendal_error)?;
            Ok(metadata_from_opendal(&self.backend, key, metadata))
        })
    }

    fn delete<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ()> {
        Box::pin(async move {
            self.operator
                .delete(key.as_str())
                .await
                .map_err(map_opendal_error)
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
            let metadata = self
                .operator
                .stat(key.as_str())
                .await
                .map_err(map_opendal_error)?;
            let reader = self
                .operator
                .reader(key.as_str())
                .await
                .map_err(map_opendal_error)?;
            let body = reader
                .into_bytes_stream(start..=end_inclusive)
                .await
                .map_err(map_opendal_error)?
                .map(|chunk| {
                    chunk.map_err(|error| {
                        ObjectStoreError::Unavailable(format!("read object body: {error}"))
                    })
                })
                .boxed();
            let mut ranged = metadata_from_opendal(&self.backend, key, metadata);
            ranged.size = end_inclusive.saturating_sub(start).saturating_add(1);
            Ok(ObjectRead {
                metadata: ranged,
                body: Box::pin(body),
            })
        })
    }

    fn presign_put<'a>(
        &'a self,
        key: &'a ObjectKey,
        content_type: &'a str,
        expires: Duration,
    ) -> ObjectStoreFuture<'a, PresignedUpload> {
        Box::pin(async move {
            let request = self
                .operator
                .presign_write_options(
                    key.as_str(),
                    expires,
                    opendal::options::WriteOptions {
                        content_type: Some(content_type.to_string()),
                        ..Default::default()
                    },
                )
                .await
                .map_err(map_opendal_error)?;
            let mut headers = BTreeMap::new();
            for (name, value) in request.header().iter() {
                if let Ok(value) = value.to_str() {
                    headers.insert(name.as_str().to_ascii_lowercase(), value.to_string());
                }
            }
            Ok(PresignedUpload {
                url: request.uri().to_string(),
                method: request.method().as_str().to_string(),
                headers,
                expires_at_unix: now_unix_ms() / 1000 + expires.as_secs(),
            })
        })
    }
}
