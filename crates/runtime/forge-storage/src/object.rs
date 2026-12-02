//! Memory and local filesystem object stores.

use crate::signed_url::{sign_download_token, sign_upload_token};
use forge_contracts::storage::{
    now_unix_ms, ObjectKey, ObjectMetadata, ObjectStore, ObjectStoreError, ObjectStoreFuture,
    ObjectStoreResult, PutObject, SignDownloadRequest, SignUploadRequest, SignedDownload,
    SignedUpload,
};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// In-memory object store for tests and single-process demos.
pub struct MemoryObjectStore {
    signing_key: Vec<u8>,
    proxy_base: String,
    inner: Mutex<HashMap<String, (ObjectMetadata, Vec<u8>)>>,
}

impl MemoryObjectStore {
    pub fn new(signing_key: impl Into<Vec<u8>>) -> Self {
        Self {
            signing_key: signing_key.into(),
            proxy_base: "https://forge.local/storage/proxy".into(),
            inner: Mutex::new(HashMap::new()),
        }
    }

    pub fn with_proxy_base(mut self, base: impl Into<String>) -> Self {
        self.proxy_base = base.into();
        self
    }
}

impl ObjectStore for MemoryObjectStore {
    fn put<'a>(&'a self, object: PutObject) -> ObjectStoreFuture<'a, ObjectMetadata> {
        Box::pin(async move {
            let meta = ObjectMetadata {
                key: object.key.clone(),
                size: object.bytes.len() as u64,
                content_type: object.content_type,
                sha256: sha256_hex(&object.bytes),
                created_at_unix_ms: now_unix_ms(),
                tags: Default::default(),
            };
            self.inner
                .lock()
                .expect("poison")
                .insert(object.key.as_str().to_string(), (meta.clone(), object.bytes));
            Ok(meta)
        })
    }

    fn get_bytes<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, Vec<u8>> {
        Box::pin(async move {
            self.inner
                .lock()
                .expect("poison")
                .get(key.as_str())
                .map(|(_, b)| b.clone())
                .ok_or_else(|| ObjectStoreError::NotFound(key.to_string()))
        })
    }

    fn head<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ObjectMetadata> {
        Box::pin(async move {
            self.inner
                .lock()
                .expect("poison")
                .get(key.as_str())
                .map(|(m, _)| m.clone())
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

    fn sign_upload<'a>(
        &'a self,
        req: SignUploadRequest,
    ) -> ObjectStoreFuture<'a, SignedUpload> {
        Box::pin(async move {
            let expires = now_unix_ms() + req.ttl.as_millis() as u64;
            let token = sign_upload_token(
                &self.signing_key,
                req.key.as_str(),
                &req.content_type,
                req.max_bytes,
                expires,
            );
            Ok(SignedUpload {
                key: req.key,
                url: format!("{}/upload?token={token}", self.proxy_base),
                expires_at_unix_ms: expires,
                content_type: req.content_type,
                max_bytes: req.max_bytes,
                headers: Default::default(),
            })
        })
    }

    fn sign_download<'a>(
        &'a self,
        req: SignDownloadRequest,
    ) -> ObjectStoreFuture<'a, SignedDownload> {
        Box::pin(async move {
            let expires = now_unix_ms() + req.ttl.as_millis() as u64;
            let token = sign_download_token(&self.signing_key, req.key.as_str(), expires);
            let via_proxy = req.sensitive;
            let url = if via_proxy {
                format!("{}/download?token={token}", self.proxy_base)
            } else {
                format!("{}/direct/{}?token={token}", self.proxy_base, req.key)
            };
            Ok(SignedDownload {
                key: req.key,
                url,
                expires_at_unix_ms: expires,
                via_proxy,
            })
        })
    }
}

/// Local filesystem object store (bytes under `root`; metadata beside blobs).
pub struct LocalObjectStore {
    root: PathBuf,
    signing_key: Vec<u8>,
    proxy_base: String,
}

impl LocalObjectStore {
    pub fn new(root: impl Into<PathBuf>, signing_key: impl Into<Vec<u8>>) -> ObjectStoreResult<Self> {
        let root = root.into();
        std::fs::create_dir_all(&root)
            .map_err(|e| ObjectStoreError::Backend(e.to_string()))?;
        Ok(Self {
            root,
            signing_key: signing_key.into(),
            proxy_base: "https://forge.local/storage/proxy".into(),
        })
    }

    fn blob_path(&self, key: &ObjectKey) -> PathBuf {
        self.root.join(key.as_str())
    }

    fn meta_path(&self, key: &ObjectKey) -> PathBuf {
        self.root.join(format!("{}.meta.json", key.as_str()))
    }
}

impl ObjectStore for LocalObjectStore {
    fn put<'a>(&'a self, object: PutObject) -> ObjectStoreFuture<'a, ObjectMetadata> {
        Box::pin(async move {
            let path = self.blob_path(&object.key);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| ObjectStoreError::Backend(e.to_string()))?;
            }
            let meta = ObjectMetadata {
                key: object.key.clone(),
                size: object.bytes.len() as u64,
                content_type: object.content_type,
                sha256: sha256_hex(&object.bytes),
                created_at_unix_ms: now_unix_ms(),
                tags: Default::default(),
            };
            // Write bytes first; if metadata write fails, remove bytes.
            std::fs::write(&path, &object.bytes)
                .map_err(|e| ObjectStoreError::Backend(e.to_string()))?;
            let meta_path = self.meta_path(&object.key);
            if let Err(e) = std::fs::write(
                &meta_path,
                serde_json::to_vec(&meta).map_err(|e| ObjectStoreError::Backend(e.to_string()))?,
            ) {
                let _ = std::fs::remove_file(&path);
                return Err(ObjectStoreError::Inconsistent(e.to_string()));
            }
            Ok(meta)
        })
    }

    fn get_bytes<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, Vec<u8>> {
        Box::pin(async move {
            std::fs::read(self.blob_path(key))
                .map_err(|_| ObjectStoreError::NotFound(key.to_string()))
        })
    }

    fn head<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ObjectMetadata> {
        Box::pin(async move {
            let raw = std::fs::read(self.meta_path(key))
                .map_err(|_| ObjectStoreError::NotFound(key.to_string()))?;
            serde_json::from_slice(&raw).map_err(|e| ObjectStoreError::Backend(e.to_string()))
        })
    }

    fn delete<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ()> {
        Box::pin(async move {
            let blob = self.blob_path(key);
            let meta = self.meta_path(key);
            if !Path::new(&blob).exists() && !Path::new(&meta).exists() {
                return Err(ObjectStoreError::NotFound(key.to_string()));
            }
            let _ = std::fs::remove_file(blob);
            let _ = std::fs::remove_file(meta);
            Ok(())
        })
    }

    fn sign_upload<'a>(
        &'a self,
        req: SignUploadRequest,
    ) -> ObjectStoreFuture<'a, SignedUpload> {
        Box::pin(async move {
            let expires = now_unix_ms() + req.ttl.as_millis() as u64;
            let token = sign_upload_token(
                &self.signing_key,
                req.key.as_str(),
                &req.content_type,
                req.max_bytes,
                expires,
            );
            Ok(SignedUpload {
                key: req.key,
                url: format!("{}/upload?token={token}", self.proxy_base),
                expires_at_unix_ms: expires,
                content_type: req.content_type,
                max_bytes: req.max_bytes,
                headers: Default::default(),
            })
        })
    }

    fn sign_download<'a>(
        &'a self,
        req: SignDownloadRequest,
    ) -> ObjectStoreFuture<'a, SignedDownload> {
        Box::pin(async move {
            let expires = now_unix_ms() + req.ttl.as_millis() as u64;
            let token = sign_download_token(&self.signing_key, req.key.as_str(), expires);
            Ok(SignedDownload {
                key: req.key,
                url: format!("{}/download?token={token}", self.proxy_base),
                expires_at_unix_ms: expires,
                via_proxy: req.sensitive,
            })
        })
    }
}
