//! Idempotent write requests via `Idempotency-Key` (Stripe-style).
//!
//! Only mutating methods are eligible. The first response for a key is stored
//! (24h) and replayed byte-for-byte with `Idempotency-Replayed: true`; a second
//! concurrent request with the same key gets 409. 5xx responses are released so
//! the client may retry safely.

use crate::middleware::{Middleware, MiddlewareFuture, Next};
use crate::response::{ResponseBody, WebResponse};
use crate::RequestEnv;
use http::StatusCode;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const HEADER: &str = "idempotency-key";
pub const REPLAY_HEADER: &str = "idempotency-replayed";
/// Completed responses are kept this long.
pub const COMPLETED_TTL: Duration = Duration::from_secs(24 * 60 * 60);
/// A claim without completion (crashed request) is retake-able after this.
pub const LEASE: Duration = Duration::from_secs(60);
const MAX_KEY_LEN: usize = 128;
const MIN_KEY_LEN: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredResponse {
    pub status: u16,
    /// Stored `Content-Type` (typically `application/json`).
    pub content_type: Option<String>,
    pub body: Vec<u8>,
}

pub enum Claim {
    /// Caller owns the key and must finish or release it.
    Execute,
    Replay(StoredResponse),
    /// Another request holds the key right now.
    Busy,
}

pub type IdempotencyFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

pub trait IdempotencyStore: Send + Sync {
    fn claim<'a>(&'a self, key: &'a str) -> IdempotencyFuture<'a, Claim>;
    fn complete<'a>(&'a self, key: &'a str, response: StoredResponse) -> IdempotencyFuture<'a, ()>;
    fn release<'a>(&'a self, key: &'a str) -> IdempotencyFuture<'a, ()>;
}

enum Entry {
    InFlight(Instant),
    Done(Instant, StoredResponse),
}

#[derive(Default)]
pub struct MemoryIdempotencyStore {
    inner: Mutex<std::collections::HashMap<String, Entry>>,
}

impl MemoryIdempotencyStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl IdempotencyStore for MemoryIdempotencyStore {
    fn claim<'a>(&'a self, key: &'a str) -> IdempotencyFuture<'a, Claim> {
        let now = Instant::now();
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.retain(|_, entry| match entry {
            Entry::InFlight(at) => now.duration_since(*at) < LEASE,
            Entry::Done(at, _) => now.duration_since(*at) < COMPLETED_TTL,
        });
        let claim = match guard.get(key) {
            Some(Entry::Done(_, stored)) => Claim::Replay(stored.clone()),
            Some(Entry::InFlight(_)) => Claim::Busy,
            None => {
                guard.insert(key.to_string(), Entry::InFlight(now));
                Claim::Execute
            }
        };
        Box::pin(async move { Ok(claim) })
    }

    fn complete<'a>(&'a self, key: &'a str, response: StoredResponse) -> IdempotencyFuture<'a, ()> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key.to_string(), Entry::Done(Instant::now(), response));
        Box::pin(async { Ok(()) })
    }

    fn release<'a>(&'a self, key: &'a str) -> IdempotencyFuture<'a, ()> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(key);
        Box::pin(async { Ok(()) })
    }
}

/// Wrap the protected router; keys are scoped by method + path so a key never
/// replays across endpoints. Clients should send an unguessable key (UUID).
pub struct IdempotencyMiddleware {
    store: std::sync::Arc<dyn IdempotencyStore>,
}

impl IdempotencyMiddleware {
    pub fn new(store: std::sync::Arc<dyn IdempotencyStore>) -> Self {
        Self { store }
    }
}

fn eligible_method(method: &http::Method) -> bool {
    matches!(
        *method,
        http::Method::POST | http::Method::PUT | http::Method::PATCH | http::Method::DELETE
    )
}

fn valid_key(key: &str) -> bool {
    (MIN_KEY_LEN..=MAX_KEY_LEN).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_graphic())
}

fn scope(method: &http::Method, path: &str, key: &str) -> String {
    format!("{method}:{path}:{key}")
}

fn stored_from(response: &WebResponse) -> Option<StoredResponse> {
    if !response.body.is_replayable() {
        return None;
    }
    let content_type = response
        .headers
        .get(http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let body = match &response.body {
        ResponseBody::Empty => Vec::new(),
        ResponseBody::Bytes(b) => b.to_vec(),
        ResponseBody::Stream(_) | ResponseBody::Upgrade(_) => return None,
    };
    Some(StoredResponse {
        status: response.status.as_u16(),
        content_type,
        body,
    })
}

fn replay(stored: StoredResponse) -> WebResponse {
    let mut headers = http::HeaderMap::new();
    if let Some(ct) = stored.content_type {
        if let Ok(v) = http::HeaderValue::from_str(&ct) {
            headers.insert(http::header::CONTENT_TYPE, v);
        }
    }
    headers.insert(REPLAY_HEADER, http::HeaderValue::from_static("true"));
    WebResponse {
        status: StatusCode::from_u16(stored.status).unwrap_or(StatusCode::OK),
        headers,
        body: ResponseBody::Bytes(bytes::Bytes::from(stored.body)),
    }
}

impl Middleware for IdempotencyMiddleware {
    fn call<'a>(&'a self, env: &'a mut RequestEnv, next: Next<'a>) -> MiddlewareFuture<'a> {
        Box::pin(async move {
            if !eligible_method(&env.parts.method) {
                return next.run(env).await;
            }
            let Some(raw) = env.parts.headers.get(HEADER).and_then(|v| v.to_str().ok()) else {
                return next.run(env).await;
            };
            let key = raw.trim();
            if !valid_key(key) {
                return WebResponse::from_error(&crate::WebError::BadRequest(
                    "invalid Idempotency-Key".into(),
                ));
            }
            let scoped = scope(&env.parts.method, env.parts.uri.path(), key);
            match self.store.claim(&scoped).await {
                Ok(Claim::Execute) => {}
                Ok(Claim::Replay(stored)) => return replay(stored),
                Ok(Claim::Busy) => {
                    return WebResponse::from_error(&crate::WebError::Conflict(
                        "request with this Idempotency-Key is still in progress".into(),
                    ));
                }
                Err(e) => {
                    tracing::warn!(error = %e, "idempotency claim failed");
                    return next.run(env).await;
                }
            }

            let response = next.run(env).await;
            if response.status.is_server_error() {
                let _ = self.store.release(&scoped).await;
            } else if let Some(stored) = stored_from(&response) {
                let _ = self.store.complete(&scoped, stored).await;
            } else {
                // Stream/Upgrade cannot be replayed — release the claim.
                let _ = self.store.release(&scoped).await;
            }
            response
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(status: u16, body: &[u8]) -> StoredResponse {
        StoredResponse {
            status,
            content_type: Some("application/json".into()),
            body: body.to_vec(),
        }
    }

    #[tokio::test]
    async fn claim_lifecycle() {
        let store = MemoryIdempotencyStore::new();
        assert!(matches!(store.claim("k").await.unwrap(), Claim::Execute));
        assert!(matches!(store.claim("k").await.unwrap(), Claim::Busy));
        store.complete("k", response(200, b"{}")).await.unwrap();
        match store.claim("k").await.unwrap() {
            Claim::Replay(stored) => assert_eq!(stored.body, b"{}"),
            _ => panic!("expected replay"),
        }
        store.release("k").await.unwrap();
        assert!(matches!(store.claim("k").await.unwrap(), Claim::Execute));
    }

    #[tokio::test]
    async fn key_validation() {
        assert!(valid_key("8b3c0d2e-1234-4abc-9def-0123456789ab"));
        assert!(!valid_key("short"));
        assert!(!valid_key("has space in it"));
        assert!(!valid_key(&"x".repeat(MAX_KEY_LEN + 1)));
    }
}
