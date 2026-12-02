//! Umbrella feature gates for optional cache capability.

#[test]
fn cache_feature_reexports_memory_facade() {
    use forge::cache::{Cache, MemoryCacheStore};
    use std::sync::Arc;

    let cache = Cache::new("demo", Arc::new(MemoryCacheStore::new())).expect("namespace");
    let _ = cache;
}

#[cfg(feature = "cache-redis")]
#[test]
fn cache_redis_feature_reexports_adapter() {
    use forge::cache_redis::RedisCacheStore;
    let _ = std::any::type_name::<RedisCacheStore>();
}
