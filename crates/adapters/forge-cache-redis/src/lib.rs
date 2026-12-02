//! Redis `CacheStore` adapter. Owns the Redis SDK; maps every Redis error to `CacheError::Backend`.

use bytes::Bytes;
use forge_contracts::cache::{CacheError, CacheFuture, CacheKey, CacheStore, CacheTtl};
use redis::aio::ConnectionManager;
use redis::AsyncCommands;

/// Join adapter prefix with a validated key.
pub fn prefixed_key(prefix: &str, key: &CacheKey) -> String {
    format!("{prefix}:{}", key.as_str())
}

/// Convert a positive TTL to Redis `EX` seconds, rounding partial seconds up (never zero).
pub fn ttl_seconds(ttl: CacheTtl) -> u64 {
    let d = ttl.duration();
    let secs = d.as_secs();
    if d.subsec_nanos() > 0 {
        secs.saturating_add(1)
    } else {
        secs.max(1)
    }
}

fn map_err(e: redis::RedisError) -> CacheError {
    CacheError::Backend(e.to_string())
}

/// Redis-backed byte cache. Clone the connection manager per operation.
#[derive(Clone)]
pub struct RedisCacheStore {
    conn: ConnectionManager,
    prefix: String,
}

impl RedisCacheStore {
    pub async fn connect(url: &str, prefix: impl Into<String>) -> Result<Self, CacheError> {
        let client = redis::Client::open(url).map_err(map_err)?;
        let conn = ConnectionManager::new(client).await.map_err(map_err)?;
        Ok(Self {
            conn,
            prefix: prefix.into(),
        })
    }

    fn key(&self, key: &CacheKey) -> String {
        prefixed_key(&self.prefix, key)
    }
}

impl CacheStore for RedisCacheStore {
    fn get<'a>(&'a self, key: &'a CacheKey) -> CacheFuture<'a, Option<Bytes>> {
        Box::pin(async move {
            let mut conn = self.conn.clone();
            let redis_key = self.key(key);
            let value: Option<Vec<u8>> = conn.get(redis_key).await.map_err(map_err)?;
            Ok(value.map(Bytes::from))
        })
    }

    fn set<'a>(
        &'a self,
        key: &'a CacheKey,
        value: Bytes,
        ttl: Option<CacheTtl>,
    ) -> CacheFuture<'a, ()> {
        Box::pin(async move {
            let mut conn = self.conn.clone();
            let redis_key = self.key(key);
            match ttl {
                Some(ttl) => {
                    let _: () = conn
                        .set_ex(redis_key, value.as_ref(), ttl_seconds(ttl))
                        .await
                        .map_err(map_err)?;
                }
                None => {
                    let _: () = conn.set(redis_key, value.as_ref()).await.map_err(map_err)?;
                }
            }
            Ok(())
        })
    }

    fn delete<'a>(&'a self, key: &'a CacheKey) -> CacheFuture<'a, ()> {
        Box::pin(async move {
            let mut conn = self.conn.clone();
            let redis_key = self.key(key);
            let _: () = conn.del(redis_key).await.map_err(map_err)?;
            Ok(())
        })
    }

    fn exists<'a>(&'a self, key: &'a CacheKey) -> CacheFuture<'a, bool> {
        Box::pin(async move {
            let mut conn = self.conn.clone();
            let redis_key = self.key(key);
            let n: bool = conn.exists(redis_key).await.map_err(map_err)?;
            Ok(n)
        })
    }
}
