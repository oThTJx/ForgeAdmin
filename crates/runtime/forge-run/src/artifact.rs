//! Tenant-scoped run artifacts with citations (Plan 5 Task 4).

use std::collections::HashMap;
use std::sync::Mutex;

use forge_contracts::run::{ArtifactRef, RunId};
use forge_contracts::storage::{ObjectBackendRef, ObjectKey, ObjectStoreError, PutObject};
use forge_storage::{MemoryObjectStore, ObjectStoreRegistry};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Citation {
    pub path: String,
    pub version: String,
}

#[derive(Debug, Clone)]
pub struct NewArtifact {
    pub name: String,
    pub kind: String,
    pub bytes: Vec<u8>,
    pub citations: Vec<Citation>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredArtifact {
    pub reference: ArtifactRef,
    pub key: String,
    pub kind: String,
    pub citations: Vec<Citation>,
    pub tenant: String,
    pub backend: ObjectBackendRef,
}

#[derive(Debug, thiserror::Error, Clone, PartialEq, Eq)]
pub enum ArtifactError {
    #[error("forbidden")]
    Forbidden,
    #[error("not found")]
    NotFound,
    #[error("invalid: {0}")]
    Invalid(String),
    #[error("store: {0}")]
    Store(String),
}

impl From<ObjectStoreError> for ArtifactError {
    fn from(e: ObjectStoreError) -> Self {
        match e {
            ObjectStoreError::Forbidden(_) => ArtifactError::Forbidden,
            ObjectStoreError::NotFound(_) => ArtifactError::NotFound,
            other => ArtifactError::Store(other.to_string()),
        }
    }
}

/// Object key: `run/{tenant}/{run_id}/{artifact_id}/{version}`.
///
/// A tenant segment is either the single-tenant marker `_none` (empty input) or
/// a canonical tenant id; anything else could repoint the key prefix.
pub fn artifact_object_key(
    tenant: &str,
    run_id: &str,
    artifact_id: &str,
    version: u32,
) -> Result<String, ArtifactError> {
    let tenant = if tenant.is_empty() {
        "_none".to_string()
    } else {
        forge_kernel::core::validate_tenant_id(tenant)
            .map_err(|e| ArtifactError::Invalid(e.to_string()))?
    };
    Ok(format!("run/{tenant}/{run_id}/{artifact_id}/{version}"))
}

pub struct RunArtifactStore {
    objects: std::sync::Arc<ObjectStoreRegistry>,
    meta: Mutex<HashMap<String, StoredArtifact>>,
}

impl RunArtifactStore {
    pub fn new() -> Self {
        let objects = std::sync::Arc::new(MemoryObjectStore::new(b"forge-run-test-key"));
        Self::with_registry(std::sync::Arc::new(ObjectStoreRegistry::single(
            "memory",
            "memory:forge-run-test",
            objects,
        )))
    }

    pub fn with_registry(objects: std::sync::Arc<ObjectStoreRegistry>) -> Self {
        Self {
            objects,
            meta: Mutex::new(HashMap::new()),
        }
    }

    pub async fn put(
        &self,
        tenant: &str,
        run_id: &RunId,
        artifact: NewArtifact,
    ) -> Result<StoredArtifact, ArtifactError> {
        if artifact.name.is_empty() {
            return Err(ArtifactError::Invalid("name required".into()));
        }
        let id = Uuid::new_v4().to_string();
        let version = 1u32;
        let key_s = artifact_object_key(tenant, &run_id.0, &id, version)?;
        let key =
            ObjectKey::new(key_s.clone()).map_err(|e| ArtifactError::Invalid(e.to_string()))?;
        let active = self.objects.active()?;
        active
            .store
            .put(PutObject {
                key: key.clone(),
                bytes: artifact.bytes.into(),
                content_type: "application/octet-stream".into(),
            })
            .await?;
        let stored = StoredArtifact {
            reference: ArtifactRef {
                id: id.clone(),
                name: artifact.name,
                version,
            },
            key: key_s.clone(),
            kind: artifact.kind,
            citations: artifact.citations,
            tenant: tenant.to_string(),
            backend: active.backend,
        };
        self.meta
            .lock()
            .expect("poison")
            .insert(key_s, stored.clone());
        Ok(stored)
    }

    /// Read bytes only when the caller tenant matches the artifact tenant.
    pub async fn get_bytes(
        &self,
        caller_tenant: &str,
        key: &str,
    ) -> Result<(Vec<u8>, StoredArtifact), ArtifactError> {
        let meta = self
            .meta
            .lock()
            .expect("poison")
            .get(key)
            .cloned()
            .ok_or(ArtifactError::NotFound)?;
        if meta.tenant != caller_tenant {
            return Err(ArtifactError::Forbidden);
        }
        let object_key =
            ObjectKey::new(key.to_string()).map_err(|e| ArtifactError::Invalid(e.to_string()))?;
        let objects = self.objects.resolve(&meta.backend)?;
        let mut read = objects.open(&object_key).await?;
        let mut bytes = Vec::with_capacity(read.metadata.size as usize);
        while let Some(chunk) = read.body.next().await {
            let chunk = chunk?;
            bytes.extend_from_slice(&chunk);
        }
        Ok((bytes, meta))
    }
}

impl Default for RunArtifactStore {
    fn default() -> Self {
        Self::new()
    }
}
