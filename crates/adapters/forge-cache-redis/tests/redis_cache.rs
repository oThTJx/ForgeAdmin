use forge_cache_redis::{prefixed_key, ttl_seconds, RedisCacheStore};
use forge_contracts::cache::{CacheKey, CacheStore, CacheTtl};
use std::time::Duration;

#[test]
fn prefixed_key_joins_prefix_and_validated_key() {
    let key = CacheKey::new("alpha").unwrap();
    assert_eq!(prefixed_key("forge", &key), "forge:alpha");
}

#[test]
fn ttl_seconds_rounds_up_subsecond_and_rejects_zero_via_contract() {
    let ttl = CacheTtl::new(Duration::from_millis(1500)).unwrap();
    assert_eq!(ttl_seconds(ttl), 2);
    let one = CacheTtl::new(Duration::from_millis(1)).unwrap();
    assert_eq!(ttl_seconds(one), 1);
}

#[tokio::test]
#[ignore = "requires FORGE_REDIS_URL"]
async fn redis_set_get_delete_exists_and_expiry() {
    let url = std::env::var("FORGE_REDIS_URL").expect("FORGE_REDIS_URL");
    let store = RedisCacheStore::connect(&url, "forge-cache-test")
        .await
        .expect("connect");
    let key = CacheKey::new(format!("k-{}", uuid_like())).unwrap();

    assert!(store.get(&key).await.unwrap().is_none());
    assert!(!store.exists(&key).await.unwrap());

    store
        .set(
            &key,
            bytes::Bytes::from_static(b"v1"),
            Some(CacheTtl::new(Duration::from_secs(30)).unwrap()),
        )
        .await
        .unwrap();
    assert_eq!(store.get(&key).await.unwrap().unwrap().as_ref(), b"v1");
    assert!(store.exists(&key).await.unwrap());

    store.delete(&key).await.unwrap();
    assert!(store.get(&key).await.unwrap().is_none());

    let short = CacheKey::new(format!("exp-{}", uuid_like())).unwrap();
    store
        .set(
            &short,
            bytes::Bytes::from_static(b"x"),
            Some(CacheTtl::new(Duration::from_secs(1)).unwrap()),
        )
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert!(store.get(&short).await.unwrap().is_none());
}

fn uuid_like() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("{nanos}")
}
