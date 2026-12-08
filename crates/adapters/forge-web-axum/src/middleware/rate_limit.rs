use axum::extract::ConnectInfo;
use axum::extract::Request;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use http::HeaderValue;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug)]
pub struct RateLimitConfig {
    pub limit: u32,
    pub window: Duration,
    pub trust_forwarded: bool,
    pub key_header: &'static str,
    state: Mutex<HashMap<String, WindowCounter>>,
}

#[derive(Debug)]
struct WindowCounter {
    window_start: Instant,
    count: u32,
}

impl RateLimitConfig {
    pub fn new(limit: u32, window: Duration) -> Self {
        Self {
            limit,
            window,
            trust_forwarded: false,
            key_header: "x-forwarded-for",
            state: Mutex::new(HashMap::new()),
        }
    }

    pub fn trust_forwarded(mut self, on: bool) -> Self {
        self.trust_forwarded = on;
        self
    }

    fn client_key(&self, req: &Request) -> String {
        if self.trust_forwarded {
            if let Some(key) = forwarded_key(req, self.key_header) {
                return key;
            }
        }
        if let Some(peer) = req.extensions().get::<ConnectInfo<SocketAddr>>() {
            return peer.0.to_string();
        }
        "anonymous".into()
    }
}

fn forwarded_key(req: &Request, header: &str) -> Option<String> {
    req.headers()
        .get(header)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.split(',').next().unwrap_or(s).trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            req.headers()
                .get("x-real-ip")
                .and_then(|v| v.to_str().ok())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
}

pub async fn rate_limit_middleware(
    config: std::sync::Arc<RateLimitConfig>,
    req: Request,
    next: Next,
) -> Response {
    let key = config.client_key(&req);
    let now = Instant::now();
    {
        let mut guard = config.state.lock().expect("rate limit");
        if guard.len() > 4096 {
            guard.retain(|_, c| now.duration_since(c.window_start) < config.window);
        }
        let entry = guard.entry(key).or_insert(WindowCounter {
            window_start: now,
            count: 0,
        });
        if now.duration_since(entry.window_start) >= config.window {
            entry.window_start = now;
            entry.count = 0;
        }
        if entry.count >= config.limit {
            let remaining = config
                .window
                .saturating_sub(now.duration_since(entry.window_start));
            let mut resp =
                crate::WebError::TooManyRequests("rate limit exceeded".into()).into_response();
            if let Ok(value) = HeaderValue::from_str(&remaining.as_secs().max(1).to_string()) {
                resp.headers_mut().insert(http::header::RETRY_AFTER, value);
            }
            return resp;
        }
        entry.count = entry.count.saturating_add(1);
    }
    next.run(req).await
}
