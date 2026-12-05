//! Onion-style middleware stack (ADR-017 / ADR-018 / ADR-023 / ADR-025).

use crate::error::WebError;
use crate::handler::ErasedHandler;
use crate::response::WebResponse;
use crate::RequestEnv;
use http::{HeaderValue, Method, StatusCode};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub type MiddlewareFuture<'a> = Pin<Box<dyn Future<Output = WebResponse> + Send + 'a>>;

/// One layer in the request onion. Call [`Next::run`] to continue.
pub trait Middleware: Send + Sync {
    fn call<'a>(&'a self, env: &'a mut RequestEnv, next: Next<'a>) -> MiddlewareFuture<'a>;
}

/// Continuation toward the route handler (or the next middleware).
pub struct Next<'a> {
    pub(crate) layers: &'a [Arc<dyn Middleware>],
    pub(crate) index: usize,
    pub(crate) handler: &'a dyn ErasedHandler,
}

impl<'a> Next<'a> {
    pub fn run(self, env: &'a mut RequestEnv) -> MiddlewareFuture<'a> {
        Box::pin(async move {
            if let Some(layer) = self.layers.get(self.index) {
                let next = Next {
                    layers: self.layers,
                    index: self.index + 1,
                    handler: self.handler,
                };
                layer.call(env, next).await
            } else {
                self.handler.call(env).await
            }
        })
    }
}

/// Insert a request id header into extensions + response.
pub struct RequestIdMiddleware {
    pub header: &'static str,
}

impl Default for RequestIdMiddleware {
    fn default() -> Self {
        Self {
            header: "x-request-id",
        }
    }
}

impl RequestIdMiddleware {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Middleware for RequestIdMiddleware {
    fn call<'a>(&'a self, env: &'a mut RequestEnv, next: Next<'a>) -> MiddlewareFuture<'a> {
        Box::pin(async move {
            let id = env
                .parts
                .headers
                .get(self.header)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            env.extensions.insert(RequestId(id.clone()));
            let mut response = next.run(env).await;
            if let Ok(value) = HeaderValue::from_str(&id) {
                response.headers.insert(self.header, value);
            }
            response
        })
    }
}

/// Typed request-id stored by [`RequestIdMiddleware`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestId(pub String);

/// Simple CORS layer (ADR-018). Handles `OPTIONS` preflight.
///
/// **Secure by default**: no origin is allowed until you call
/// [`CorsMiddleware::allow_origin`] / [`CorsMiddleware::allow_origins`].
/// An admin API should never ship `*`.
pub struct CorsMiddleware {
    pub allow_origin: &'static str,
    /// Dynamic allowlist (e.g. C-end H5). When non-empty, the request `Origin`
    /// is echoed only if it matches an entry exactly.
    pub allow_origins: Vec<String>,
    pub allow_methods: &'static str,
    pub allow_headers: &'static str,
    pub max_age_secs: u32,
}

impl Default for CorsMiddleware {
    fn default() -> Self {
        Self {
            allow_origin: "",
            allow_origins: Vec::new(),
            allow_methods: "GET, POST, PUT, PATCH, DELETE, OPTIONS",
            allow_headers: "authorization, content-type, x-request-id",
            max_age_secs: 600,
        }
    }
}

impl CorsMiddleware {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn allow_origin(mut self, origin: &'static str) -> Self {
        assert!(
            origin != "*",
            "wildcard Access-Control-Allow-Origin is forbidden for Forge Admin APIs"
        );
        self.allow_origin = origin;
        self
    }

    pub fn allow_origins(mut self, origins: impl IntoIterator<Item = String>) -> Self {
        let list: Vec<String> = origins
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        assert!(
            list.iter().all(|o| o != "*"),
            "wildcard Access-Control-Allow-Origin is forbidden for Forge Admin APIs"
        );
        self.allow_origins = list;
        self
    }

    fn resolve_origin(&self, request_origin: Option<&str>) -> Option<String> {
        if !self.allow_origins.is_empty() {
            let Some(req) = request_origin else {
                return None;
            };
            return self
                .allow_origins
                .iter()
                .find(|o| o.as_str() == req)
                .cloned();
        }
        if self.allow_origin.is_empty() {
            None
        } else {
            Some(self.allow_origin.to_string())
        }
    }

    fn apply_headers(&self, response: &mut WebResponse, request_origin: Option<&str>) {
        let Some(origin) = self.resolve_origin(request_origin) else {
            return;
        };
        if let Ok(v) = HeaderValue::from_str(&origin) {
            response
                .headers
                .insert(http::header::ACCESS_CONTROL_ALLOW_ORIGIN, v);
        }
        if let Ok(v) = HeaderValue::from_str(self.allow_methods) {
            response
                .headers
                .insert(http::header::ACCESS_CONTROL_ALLOW_METHODS, v);
        }
        if let Ok(v) = HeaderValue::from_str(self.allow_headers) {
            response
                .headers
                .insert(http::header::ACCESS_CONTROL_ALLOW_HEADERS, v);
        }
        if let Ok(v) = HeaderValue::from_str(&self.max_age_secs.to_string()) {
            response
                .headers
                .insert(http::header::ACCESS_CONTROL_MAX_AGE, v);
        }
    }

    fn cors_enabled(&self) -> bool {
        !self.allow_origin.is_empty() || !self.allow_origins.is_empty()
    }
}

impl Middleware for CorsMiddleware {
    fn call<'a>(&'a self, env: &'a mut RequestEnv, next: Next<'a>) -> MiddlewareFuture<'a> {
        Box::pin(async move {
            if !self.cors_enabled() {
                return next.run(env).await;
            }
            let request_origin = env
                .parts
                .headers
                .get(http::header::ORIGIN)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string());
            if env.parts.method == Method::OPTIONS {
                let mut response = WebResponse {
                    status: StatusCode::NO_CONTENT,
                    headers: Default::default(),
                    body: crate::response::ResponseBody::Empty,
                };
                self.apply_headers(&mut response, request_origin.as_deref());
                return response;
            }
            let mut response = next.run(env).await;
            self.apply_headers(&mut response, request_origin.as_deref());
            response
        })
    }
}

/// Fixed-window in-memory rate limiter (ADR-018).
///
/// Default key is the **socket peer address** on [`crate::RequestParts::peer`].
/// Forwarded headers are client-controlled, so they are only read when
/// [`RateLimitMiddleware::trust_forwarded`] is enabled — and only behind a
/// proxy that overwrites them. In-memory state is per process; use a shared
/// backend for multi-instance deployments.
pub struct RateLimitMiddleware {
    pub limit: u32,
    pub window: Duration,
    state: Mutex<HashMap<String, WindowCounter>>,
    pub key_header: &'static str,
    pub trust_forwarded: bool,
}

struct WindowCounter {
    window_start: Instant,
    count: u32,
}

impl RateLimitMiddleware {
    pub fn new(limit: u32, window: Duration) -> Self {
        Self {
            limit,
            window,
            state: Mutex::new(HashMap::new()),
            key_header: "x-forwarded-for",
            trust_forwarded: false,
        }
    }

    /// Read the client address from `key_header` / `x-real-ip` instead of the
    /// socket peer. Only enable behind a proxy that rewrites these headers.
    pub fn trust_forwarded(mut self, on: bool) -> Self {
        self.trust_forwarded = on;
        self
    }

    fn client_key(&self, env: &RequestEnv) -> String {
        if self.trust_forwarded {
            if let Some(key) = forwarded_key(env, self.key_header) {
                return key;
            }
        }
        if let Some(peer) = env.parts.peer {
            return peer.to_string();
        }
        "anonymous".into()
    }
}

fn forwarded_key(env: &RequestEnv, header: &str) -> Option<String> {
    env.parts
        .headers
        .get(header)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.split(',').next().unwrap_or(s).trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            env.parts
                .headers
                .get("x-real-ip")
                .and_then(|v| v.to_str().ok())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
}

impl Middleware for RateLimitMiddleware {
    fn call<'a>(&'a self, env: &'a mut RequestEnv, next: Next<'a>) -> MiddlewareFuture<'a> {
        Box::pin(async move {
            let key = self.client_key(env);
            let now = Instant::now();
            {
                let mut guard = self.state.lock().expect("rate limit");
                if guard.len() > 4096 {
                    guard.retain(|_, c| now.duration_since(c.window_start) < self.window);
                }
                let entry = guard.entry(key).or_insert(WindowCounter {
                    window_start: now,
                    count: 0,
                });
                if now.duration_since(entry.window_start) >= self.window {
                    entry.window_start = now;
                    entry.count = 0;
                }
                if entry.count >= self.limit {
                    let remaining = self
                        .window
                        .saturating_sub(now.duration_since(entry.window_start));
                    let mut resp = WebResponse::from_error(&WebError::TooManyRequests(
                        "rate limit exceeded".into(),
                    ));
                    if let Ok(value) =
                        http::HeaderValue::from_str(&remaining.as_secs().max(1).to_string())
                    {
                        resp.headers.insert(http::header::RETRY_AFTER, value);
                    }
                    return resp;
                }
                entry.count = entry.count.saturating_add(1);
            }
            next.run(env).await
        })
    }
}

/// One completed request for [`AccessLogMiddleware`] (ADR-019).
#[derive(Debug, Clone)]
pub struct AccessLogRecord {
    pub method: Method,
    pub path: String,
    pub status: StatusCode,
    pub duration: Duration,
    pub request_id: Option<String>,
}

/// Sink for access-log records.
pub trait AccessLogSink: Send + Sync {
    fn log(&self, record: AccessLogRecord);
}

/// Writes access lines to stderr (demo default).
#[derive(Debug, Default)]
pub struct StderrAccessLog;

impl AccessLogSink for StderrAccessLog {
    fn log(&self, record: AccessLogRecord) {
        let rid = record.request_id.as_deref().unwrap_or("-");
        eprintln!(
            "access method={} path={} status={} duration_ms={} request_id={rid}",
            record.method,
            record.path,
            record.status.as_u16(),
            record.duration.as_millis()
        );
    }
}

/// Access-log sink that emits structured [`tracing`] events (OTel bridge via `forge-obs`).
#[derive(Debug, Default)]
pub struct TracingAccessLog;

impl AccessLogSink for TracingAccessLog {
    fn log(&self, record: AccessLogRecord) {
        tracing::info!(
            method = %record.method,
            path = %record.path,
            status = record.status.as_u16(),
            duration_ms = record.duration.as_millis() as u64,
            request_id = record.request_id.as_deref().unwrap_or("-"),
            "http.access"
        );
    }
}

/// Baseline browser / proxy security response headers (ADR-025).
///
/// Defaults are API-oriented (deny framing, nosniff). CSP / Permissions-Policy
/// stay opt-in because many JSON APIs break under a locked CSP.
pub struct SecurityHeadersMiddleware {
    pub frame_options: &'static str,
    pub content_type_options: &'static str,
    pub referrer_policy: &'static str,
    pub permissions_policy: Option<&'static str>,
    pub content_security_policy: Option<&'static str>,
}

impl Default for SecurityHeadersMiddleware {
    fn default() -> Self {
        Self {
            frame_options: "DENY",
            content_type_options: "nosniff",
            referrer_policy: "no-referrer",
            permissions_policy: None,
            content_security_policy: None,
        }
    }
}

impl SecurityHeadersMiddleware {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn frame_options(mut self, value: &'static str) -> Self {
        self.frame_options = value;
        self
    }

    pub fn content_security_policy(mut self, value: &'static str) -> Self {
        self.content_security_policy = Some(value);
        self
    }

    pub fn permissions_policy(mut self, value: &'static str) -> Self {
        self.permissions_policy = Some(value);
        self
    }

    fn apply(&self, response: &mut WebResponse) {
        if let Ok(v) = HeaderValue::from_str(self.frame_options) {
            response.headers.insert("x-frame-options", v);
        }
        if let Ok(v) = HeaderValue::from_str(self.content_type_options) {
            response.headers.insert("x-content-type-options", v);
        }
        if let Ok(v) = HeaderValue::from_str(self.referrer_policy) {
            response.headers.insert("referrer-policy", v);
        }
        if let Some(policy) = self.permissions_policy {
            if let Ok(v) = HeaderValue::from_str(policy) {
                response.headers.insert("permissions-policy", v);
            }
        }
        if let Some(csp) = self.content_security_policy {
            if let Ok(v) = HeaderValue::from_str(csp) {
                response.headers.insert("content-security-policy", v);
            }
        }
    }
}

impl Middleware for SecurityHeadersMiddleware {
    fn call<'a>(&'a self, env: &'a mut RequestEnv, next: Next<'a>) -> MiddlewareFuture<'a> {
        Box::pin(async move {
            let mut response = next.run(env).await;
            self.apply(&mut response);
            response
        })
    }
}

/// Abort the inner stack if it exceeds `timeout` (ADR-023). Returns HTTP 504.
pub struct TimeoutMiddleware {
    pub timeout: Duration,
}

impl TimeoutMiddleware {
    pub fn new(timeout: Duration) -> Self {
        Self { timeout }
    }
}

impl Middleware for TimeoutMiddleware {
    fn call<'a>(&'a self, env: &'a mut RequestEnv, next: Next<'a>) -> MiddlewareFuture<'a> {
        Box::pin(async move {
            match tokio::time::timeout(self.timeout, next.run(env)).await {
                Ok(response) => response,
                Err(_) => WebResponse::from_error(&WebError::GatewayTimeout(format!(
                    "handler exceeded {:?}",
                    self.timeout
                ))),
            }
        })
    }
}

/// Records method / path / status / duration after the inner stack returns.
pub struct AccessLogMiddleware {
    sink: Arc<dyn AccessLogSink>,
}

impl AccessLogMiddleware {
    pub fn new(sink: Arc<dyn AccessLogSink>) -> Self {
        Self { sink }
    }

    pub fn stderr() -> Self {
        Self::new(Arc::new(StderrAccessLog))
    }
}

impl Middleware for AccessLogMiddleware {
    fn call<'a>(&'a self, env: &'a mut RequestEnv, next: Next<'a>) -> MiddlewareFuture<'a> {
        Box::pin(async move {
            let method = env.parts.method.clone();
            let path = env.parts.uri.path().to_string();
            let started = Instant::now();
            let response = next.run(env).await;
            // Read after `next` so RequestIdMiddleware may run either outside or inside.
            let request_id = env.extensions.get::<RequestId>().map(|r| r.0.clone());
            self.sink.log(AccessLogRecord {
                method,
                path,
                status: response.status,
                duration: started.elapsed(),
                request_id,
            });
            response
        })
    }
}
