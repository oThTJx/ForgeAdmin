//! Thread-safe active/historical object backend registry.

use forge_contracts::storage::{
    ActiveObjectStore, ObjectBackendRef, ObjectByteStream, ObjectKey, ObjectMetadata, ObjectRead,
    ObjectStore, ObjectStoreError, ObjectStoreFuture, PresignedUpload, PutObject,
};
use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};
use std::time::Duration;

#[derive(Default)]
struct RegistryState {
    stores: BTreeMap<ObjectBackendRef, Arc<dyn ObjectStore>>,
    active: Option<ObjectBackendRef>,
}

#[derive(Clone, Default)]
pub struct ObjectStoreRegistry {
    state: Arc<RwLock<RegistryState>>,
}

impl ObjectStoreRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn single(
        provider: impl Into<String>,
        fingerprint: impl Into<String>,
        store: Arc<dyn ObjectStore>,
    ) -> Self {
        let registry = Self::new();
        let backend = ObjectBackendRef {
            provider: provider.into(),
            fingerprint: fingerprint.into(),
        };
        registry.register(backend.clone(), store);
        registry.activate(backend).expect("single backend");
        registry
    }

    pub fn register(&self, backend: ObjectBackendRef, store: Arc<dyn ObjectStore>) {
        self.state
            .write()
            .expect("registry lock")
            .stores
            .insert(backend, store);
    }

    pub fn activate(&self, backend: ObjectBackendRef) -> Result<(), ObjectStoreError> {
        let mut state = self.state.write().expect("registry lock");
        if !state.stores.contains_key(&backend) {
            return Err(ObjectStoreError::Unavailable(format!(
                "backend {} / {} is not registered",
                backend.provider, backend.fingerprint
            )));
        }
        state.active = Some(backend);
        Ok(())
    }

    pub fn active(&self) -> Result<ActiveObjectStore, ObjectStoreError> {
        let state = self.state.read().expect("registry lock");
        let backend = state
            .active
            .clone()
            .ok_or_else(|| ObjectStoreError::Unavailable("no active storage backend".into()))?;
        let store = state.stores.get(&backend).cloned().ok_or_else(|| {
            ObjectStoreError::Unavailable(format!(
                "active backend {} / {} is not registered",
                backend.provider, backend.fingerprint
            ))
        })?;
        Ok(ActiveObjectStore { backend, store })
    }

    pub fn resolve(
        &self,
        backend: &ObjectBackendRef,
    ) -> Result<Arc<dyn ObjectStore>, ObjectStoreError> {
        self.state
            .read()
            .expect("registry lock")
            .stores
            .get(backend)
            .cloned()
            .ok_or_else(|| {
                ObjectStoreError::Unavailable(format!(
                    "storage backend {} / {} is unavailable",
                    backend.provider, backend.fingerprint
                ))
            })
    }

    pub fn facade(&self) -> Arc<dyn ObjectStore> {
        Arc::new(RegistryFacade(self.clone()))
    }
}

struct RegistryFacade(ObjectStoreRegistry);

impl ObjectStore for RegistryFacade {
    fn put<'a>(&'a self, object: PutObject) -> ObjectStoreFuture<'a, ObjectMetadata> {
        Box::pin(async move { self.0.active()?.store.put(object).await })
    }

    fn put_stream<'a>(
        &'a self,
        key: ObjectKey,
        content_type: String,
        max_bytes: u64,
        body: ObjectByteStream,
    ) -> ObjectStoreFuture<'a, ObjectMetadata> {
        Box::pin(async move {
            self.0
                .active()?
                .store
                .put_stream(key, content_type, max_bytes, body)
                .await
        })
    }

    fn open<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ObjectRead> {
        Box::pin(async move { self.0.active()?.store.open(key).await })
    }

    fn head<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ObjectMetadata> {
        Box::pin(async move { self.0.active()?.store.head(key).await })
    }

    fn delete<'a>(&'a self, key: &'a ObjectKey) -> ObjectStoreFuture<'a, ()> {
        Box::pin(async move { self.0.active()?.store.delete(key).await })
    }

    fn presign_put<'a>(
        &'a self,
        key: &'a ObjectKey,
        content_type: &'a str,
        expires: Duration,
    ) -> ObjectStoreFuture<'a, PresignedUpload> {
        Box::pin(async move {
            self.0
                .active()?
                .store
                .presign_put(key, content_type, expires)
                .await
        })
    }

    fn open_range<'a>(
        &'a self,
        key: &'a ObjectKey,
        start: u64,
        end_inclusive: u64,
    ) -> ObjectStoreFuture<'a, ObjectRead> {
        Box::pin(async move {
            self.0
                .active()?
                .store
                .open_range(key, start, end_inclusive)
                .await
        })
    }
}
