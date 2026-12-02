//! In-memory TTL-aware `CacheStore`.

use bytes::Bytes;
use forge_contracts::cache::{CacheFuture, CacheKey, CacheStore, CacheTtl};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Instant;

#[derive(Debug, Default)]
pub struct MemoryCacheStore {
    inner: Mutex<HashMap<String, Entry>>,
}

#[derive(Debug, Clone)]
struct Entry {
    value: Bytes,
    expires_at: Option<Instant>,
}

impl MemoryCacheStore {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(HashMap::new()),
        }
    }
}

impl CacheStore for MemoryCacheStore {
    fn get<'a>(&'a self, key: &'a CacheKey) -> CacheFuture<'a, Option<Bytes>> {
        Box::pin(async move {
            let mut map = self.inner.lock().expect("memory cache poisoned");
            Ok(take_fresh(&mut map, key.as_str()).map(|e| e.value))
        })
    }

    fn set<'a>(
        &'a self,
        key: &'a CacheKey,
        value: Bytes,
        ttl: Option<CacheTtl>,
    ) -> CacheFuture<'a, ()> {
        Box::pin(async move {
            let expires_at = ttl.map(|t| Instant::now() + t.duration());
            let mut map = self.inner.lock().expect("memory cache poisoned");
            map.insert(
                key.as_str().to_owned(),
                Entry {
                    value,
                    expires_at,
                },
            );
            Ok(())
        })
    }

    fn delete<'a>(&'a self, key: &'a CacheKey) -> CacheFuture<'a, ()> {
        Box::pin(async move {
            let mut map = self.inner.lock().expect("memory cache poisoned");
            map.remove(key.as_str());
            Ok(())
        })
    }

    fn exists<'a>(&'a self, key: &'a CacheKey) -> CacheFuture<'a, bool> {
        Box::pin(async move {
            let mut map = self.inner.lock().expect("memory cache poisoned");
            Ok(take_fresh(&mut map, key.as_str()).is_some())
        })
    }
}

fn take_fresh(map: &mut HashMap<String, Entry>, key: &str) -> Option<Entry> {
    let expired = map
        .get(key)
        .map(|e| e.expires_at.is_some_and(|at| at <= Instant::now()))
        .unwrap_or(false);
    if expired {
        map.remove(key);
        return None;
    }
    map.get(key).cloned()
}
