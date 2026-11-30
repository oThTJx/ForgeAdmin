//! Prototype A: trait bind, qualifiers, type erase/restore, duplicate key.

use forge_kernel::di::{ContainerBuilder, DiError};
use std::sync::Arc;

trait Cache: Send + Sync {
    fn name(&self) -> &str;
}

struct RedisCache;
struct MemoryCache;

impl Cache for RedisCache {
    fn name(&self) -> &str {
        "redis"
    }
}

impl Cache for MemoryCache {
    fn name(&self) -> &str {
        "memory"
    }
}

#[tokio::test]
async fn bind_and_resolve_trait_object() {
    let mut b = ContainerBuilder::new();
    b.bind::<dyn Cache>(|| Ok(Arc::new(RedisCache) as Arc<dyn Cache>))
        .unwrap();
    let c = b.build().unwrap();
    let cache = c.resolve::<dyn Cache>().await.unwrap();
    assert_eq!(cache.name(), "redis");
}

#[tokio::test]
async fn qualified_providers_are_distinct() {
    let mut b = ContainerBuilder::new();
    b.bind_named::<dyn Cache>("redis", || Ok(Arc::new(RedisCache) as Arc<dyn Cache>))
        .unwrap();
    b.bind_named::<dyn Cache>("memory", || Ok(Arc::new(MemoryCache) as Arc<dyn Cache>))
        .unwrap();
    let c = b.build().unwrap();

    let redis = c.resolve_named::<dyn Cache>("redis").await.unwrap();
    let memory = c.resolve_named::<dyn Cache>("memory").await.unwrap();
    assert_eq!(redis.name(), "redis");
    assert_eq!(memory.name(), "memory");
    assert!(!Arc::ptr_eq(&redis, &memory));
}

#[tokio::test]
async fn duplicate_registration_fails() {
    let mut b = ContainerBuilder::new();
    b.bind::<dyn Cache>(|| Ok(Arc::new(RedisCache) as Arc<dyn Cache>))
        .unwrap();
    let err = b
        .bind::<dyn Cache>(|| Ok(Arc::new(MemoryCache) as Arc<dyn Cache>))
        .unwrap_err();
    assert!(matches!(err, DiError::DuplicateRegistration(_)));
}
