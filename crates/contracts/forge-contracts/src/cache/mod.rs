//! Transport-neutral cache contracts.
//!
//! Cache is optional and never authoritative for identity, permissions, or sessions.
//! Missing and expired entries return `None`; backend failures must not look like misses.

use bytes::Bytes;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;
use thiserror::Error;

pub type CacheFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, CacheError>> + Send + 'a>>;
pub type CacheResult<T> = Result<T, CacheError>;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CacheError {
    #[error("invalid cache key: {0}")]
    InvalidKey(String),
    #[error("invalid cache ttl")]
    InvalidTtl,
    #[error("cache backend error: {0}")]
    Backend(String),
    #[error("cache encoding error: {0}")]
    Encoding(String),
}

/// Validated opaque cache key (≤512 bytes, no control characters).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CacheKey(String);

impl CacheKey {
    pub fn new(raw: impl Into<String>) -> Result<Self, CacheError> {
        let raw = raw.into();
        if raw.is_empty() {
            return Err(CacheError::InvalidKey("empty".into()));
        }
        if raw.len() > 512 {
            return Err(CacheError::InvalidKey("too long".into()));
        }
        if raw.chars().any(|c| c.is_control()) {
            return Err(CacheError::InvalidKey("control character".into()));
        }
        Ok(Self(raw))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for CacheKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Positive TTL for cache entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheTtl(Duration);

impl CacheTtl {
    pub fn new(ttl: Duration) -> Result<Self, CacheError> {
        if ttl.is_zero() {
            return Err(CacheError::InvalidTtl);
        }
        Ok(Self(ttl))
    }

    pub fn duration(&self) -> Duration {
        self.0
    }
}

/// Object-safe byte cache. Adapters own upstream SDK types.
pub trait CacheStore: Send + Sync {
    fn get<'a>(&'a self, key: &'a CacheKey) -> CacheFuture<'a, Option<Bytes>>;
    fn set<'a>(
        &'a self,
        key: &'a CacheKey,
        value: Bytes,
        ttl: Option<CacheTtl>,
    ) -> CacheFuture<'a, ()>;
    fn delete<'a>(&'a self, key: &'a CacheKey) -> CacheFuture<'a, ()>;
    fn exists<'a>(&'a self, key: &'a CacheKey) -> CacheFuture<'a, bool>;
}
