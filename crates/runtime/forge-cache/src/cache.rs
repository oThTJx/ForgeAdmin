//! Namespaced facade over an object-safe `CacheStore`.

use bytes::Bytes;
use forge_contracts::cache::{CacheError, CacheKey, CacheStore, CacheTtl};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::sync::Arc;
use std::time::Duration;

/// Application-facing cache with a fixed namespace prefix.
#[derive(Clone)]
pub struct Cache {
    namespace: String,
    store: Arc<dyn CacheStore>,
}

impl std::fmt::Debug for Cache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cache")
            .field("namespace", &self.namespace)
            .finish_non_exhaustive()
    }
}

impl Cache {
    pub fn new(
        namespace: impl Into<String>,
        store: Arc<dyn CacheStore>,
    ) -> Result<Self, CacheError> {
        let namespace = namespace.into();
        // Reuse key validation so empty / control / overlong namespaces fail the same way.
        let _ = CacheKey::new(namespace.clone())?;
        Ok(Self { namespace, store })
    }

    fn namespaced(&self, key: &str) -> Result<CacheKey, CacheError> {
        let raw = format!("{}:{}", self.namespace, key);
        CacheKey::new(raw)
    }

    pub async fn get(&self, key: &str) -> Result<Option<Bytes>, CacheError> {
        let key = self.namespaced(key)?;
        self.store.get(&key).await
    }

    pub async fn set(
        &self,
        key: &str,
        value: Bytes,
        ttl: Option<Duration>,
    ) -> Result<(), CacheError> {
        let key = self.namespaced(key)?;
        let ttl = ttl.map(CacheTtl::new).transpose()?;
        self.store.set(&key, value, ttl).await
    }

    pub async fn forget(&self, key: &str) -> Result<(), CacheError> {
        let key = self.namespaced(key)?;
        self.store.delete(&key).await
    }

    pub async fn exists(&self, key: &str) -> Result<bool, CacheError> {
        let key = self.namespaced(key)?;
        self.store.exists(&key).await
    }

    pub async fn get_json<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>, CacheError> {
        match self.get(key).await? {
            None => Ok(None),
            Some(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|e| CacheError::Encoding(e.to_string())),
        }
    }

    pub async fn set_json<T: Serialize>(
        &self,
        key: &str,
        value: &T,
        ttl: Option<Duration>,
    ) -> Result<(), CacheError> {
        let bytes = serde_json::to_vec(value).map_err(|e| CacheError::Encoding(e.to_string()))?;
        self.set(key, Bytes::from(bytes), ttl).await
    }
}
