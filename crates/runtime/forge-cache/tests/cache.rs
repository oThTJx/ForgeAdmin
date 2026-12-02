use bytes::Bytes;
use forge_cache::{Cache, MemoryCacheStore};
use forge_contracts::cache::{CacheError, CacheKey, CacheStore, CacheTtl};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Demo {
    id: u32,
    name: String,
}

struct OfflineStore;

impl CacheStore for OfflineStore {
    fn get<'a>(
        &'a self,
        _key: &'a CacheKey,
    ) -> forge_contracts::cache::CacheFuture<'a, Option<Bytes>> {
        Box::pin(async { Err(CacheError::Backend("offline".into())) })
    }

    fn set<'a>(
        &'a self,
        _key: &'a CacheKey,
        _value: Bytes,
        _ttl: Option<CacheTtl>,
    ) -> forge_contracts::cache::CacheFuture<'a, ()> {
        Box::pin(async { Err(CacheError::Backend("offline".into())) })
    }

    fn delete<'a>(&'a self, _key: &'a CacheKey) -> forge_contracts::cache::CacheFuture<'a, ()> {
        Box::pin(async { Err(CacheError::Backend("offline".into())) })
    }

    fn exists<'a>(&'a self, _key: &'a CacheKey) -> forge_contracts::cache::CacheFuture<'a, bool> {
        Box::pin(async { Err(CacheError::Backend("offline".into())) })
    }
}

#[tokio::test]
async fn memory_get_set_delete_exists_and_overwrite() {
    let cache = Cache::new("demo", Arc::new(MemoryCacheStore::new())).unwrap();
    assert!(cache.get("k").await.unwrap().is_none());
    assert!(!cache.exists("k").await.unwrap());

    cache
        .set("k", Bytes::from_static(b"one"), None)
        .await
        .unwrap();
    assert_eq!(cache.get("k").await.unwrap().unwrap().as_ref(), b"one");
    assert!(cache.exists("k").await.unwrap());

    cache
        .set("k", Bytes::from_static(b"two"), None)
        .await
        .unwrap();
    assert_eq!(cache.get("k").await.unwrap().unwrap().as_ref(), b"two");

    cache.forget("k").await.unwrap();
    assert!(cache.get("k").await.unwrap().is_none());
    assert!(!cache.exists("k").await.unwrap());
}

#[tokio::test]
async fn memory_expiry_returns_none() {
    let cache = Cache::new("demo", Arc::new(MemoryCacheStore::new())).unwrap();
    cache
        .set(
            "expiring",
            Bytes::from_static(b"x"),
            Some(Duration::from_millis(40)),
        )
        .await
        .unwrap();
    assert!(cache.get("expiring").await.unwrap().is_some());
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert!(cache.get("expiring").await.unwrap().is_none());
    assert!(!cache.exists("expiring").await.unwrap());
}

#[tokio::test]
async fn namespaces_isolate_keys() {
    let store = Arc::new(MemoryCacheStore::new());
    let a = Cache::new("a", store.clone()).unwrap();
    let b = Cache::new("b", store).unwrap();
    a.set("k", Bytes::from_static(b"A"), None).await.unwrap();
    b.set("k", Bytes::from_static(b"B"), None).await.unwrap();
    assert_eq!(a.get("k").await.unwrap().unwrap().as_ref(), b"A");
    assert_eq!(b.get("k").await.unwrap().unwrap().as_ref(), b"B");
}

#[tokio::test]
async fn json_roundtrip_and_malformed_encoding() {
    let cache = Cache::new("json", Arc::new(MemoryCacheStore::new())).unwrap();
    let value = Demo {
        id: 7,
        name: "seven".into(),
    };
    cache
        .set_json("demo", &value, Some(Duration::from_secs(30)))
        .await
        .unwrap();
    assert_eq!(cache.get_json::<Demo>("demo").await.unwrap(), Some(value));

    cache
        .set("bad", Bytes::from_static(b"{"), None)
        .await
        .unwrap();
    match cache.get_json::<Demo>("bad").await {
        Err(CacheError::Encoding(_)) => {}
        other => panic!("expected Encoding, got {other:?}"),
    }
}

#[tokio::test]
async fn backend_errors_propagate() {
    let cache = Cache::new("x", Arc::new(OfflineStore)).unwrap();
    assert_eq!(
        cache.get("k").await.unwrap_err(),
        CacheError::Backend("offline".into())
    );
    assert_eq!(
        cache
            .set("k", Bytes::from_static(b"v"), None)
            .await
            .unwrap_err(),
        CacheError::Backend("offline".into())
    );
}

#[test]
fn cache_rejects_empty_namespace() {
    assert_eq!(
        Cache::new("", Arc::new(MemoryCacheStore::new())).unwrap_err(),
        CacheError::InvalidKey("empty".into())
    );
}
