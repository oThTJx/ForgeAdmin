//! Idempotent write requests via `Idempotency-Key` (Stripe-style).

use axum::body::Body;
use axum::extract::Request;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use http::StatusCode;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const HEADER: &str = "idempotency-key";
pub const REPLAY_HEADER: &str = "idempotency-replayed";
pub const COMPLETED_TTL: Duration = Duration::from_secs(24 * 60 * 60);
pub const LEASE: Duration = Duration::from_secs(60);
const MAX_KEY_LEN: usize = 128;
const MIN_KEY_LEN: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredResponse {
    pub status: u16,
    pub content_type: Option<String>,
    pub body: Vec<u8>,
}

pub enum Claim {
    Execute,
    Replay(StoredResponse),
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

fn replay(stored: StoredResponse) -> Response {
    let mut builder =
        Response::builder().status(StatusCode::from_u16(stored.status).unwrap_or(StatusCode::OK));
    if let Some(ct) = stored.content_type {
        if let Ok(v) = http::HeaderValue::from_str(&ct) {
            builder = builder.header(http::header::CONTENT_TYPE, v);
        }
    }
    builder = builder.header(REPLAY_HEADER, "true");
    builder
        .body(Body::from(stored.body))
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

/// Tower/Axum middleware: claim → run → complete/release.
pub async fn idempotency_middleware(
    store: Arc<dyn IdempotencyStore>,
    req: Request,
    next: Next,
) -> Response {
    if !eligible_method(req.method()) {
        return next.run(req).await;
    }
    let Some(raw) = req
        .headers()
        .get(HEADER)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
    else {
        return next.run(req).await;
    };
    let key = raw.trim();
    if !valid_key(key) {
        return crate::WebError::BadRequest("invalid Idempotency-Key".into()).into_response();
    }
    let scoped = scope(req.method(), req.uri().path(), key);
    match store.claim(&scoped).await {
        Ok(Claim::Execute) => {}
        Ok(Claim::Replay(stored)) => return replay(stored),
        Ok(Claim::Busy) => {
            return crate::WebError::Conflict(
                "request with this Idempotency-Key is still in progress".into(),
            )
            .into_response();
        }
        Err(e) => {
            tracing::warn!(error = %e, "idempotency claim failed");
            return next.run(req).await;
        }
    }

    let response = next.run(req).await;
    if response.status().is_server_error() {
        let _ = store.release(&scoped).await;
        return response;
    }

    let status = response.status();
    let content_type = response
        .headers()
        .get(http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let (parts, body) = response.into_parts();
    match axum::body::to_bytes(body, 16 * 1024 * 1024).await {
        Ok(bytes) => {
            let stored = StoredResponse {
                status: status.as_u16(),
                content_type,
                body: bytes.to_vec(),
            };
            let _ = store.complete(&scoped, stored).await;
            Response::from_parts(parts, Body::from(bytes))
        }
        Err(_) => {
            let _ = store.release(&scoped).await;
            Response::from_parts(parts, Body::empty())
        }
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
}
