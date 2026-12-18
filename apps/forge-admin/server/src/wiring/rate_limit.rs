//! Per-key request limiting for authenticated admin traffic (W7-3 leftover).
//!
//! Disabled unless `FORGE_ADMIN_RATE_LIMIT_RPM` is set. The key is the
//! tenant-product instance when the session is bound to one, otherwise the user
//! id, so one noisy tenant cannot consume another tenant's budget.

use std::sync::{Mutex, OnceLock};

use axum::extract::Request;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use forge_admin_runtime::usage::RateLimiter;
use forge_auth::CurrentUser;
use forge_web_axum::WebError;

static LIMITER: OnceLock<Mutex<RateLimiter>> = OnceLock::new();
static LIMIT_PER_MINUTE: OnceLock<u32> = OnceLock::new();

/// Pure decision, shared with tests.
pub fn decide(limiter: &mut RateLimiter, limit: u32, key: &str, now_unix: u64) -> bool {
    limiter.check(key, now_unix, limit).is_ok()
}

pub fn install_from_rpm(rpm: u32) {
    if rpm == 0 {
        return;
    }
    let _ = LIMIT_PER_MINUTE.set(rpm);
    let _ = LIMITER.set(Mutex::new(RateLimiter::default()));
}

pub fn allow(key: &str, now_unix: u64) -> bool {
    let (Some(limit), Some(limiter)) = (LIMIT_PER_MINUTE.get(), LIMITER.get()) else {
        return true;
    };
    match limiter.lock() {
        Ok(mut limiter) => decide(&mut limiter, *limit, key, now_unix),
        Err(_) => true,
    }
}

fn key_for(user: &CurrentUser) -> String {
    match user.tenant_product_id() {
        Some(tenant_product_id) => tenant_product_id.to_string(),
        None => format!("user:{}", user.user.id),
    }
}

pub async fn product_rate_limit_middleware(req: Request, next: Next) -> Response {
    let key = req.extensions().get::<CurrentUser>().map(key_for);
    if let Some(key) = key {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        if !allow(&key, now) {
            return WebError::TooManyRequests("rate limit exceeded".into()).into_response();
        }
    }
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_isolated_and_windows_reset() {
        let mut limiter = RateLimiter::default();
        assert!(decide(&mut limiter, 2, "acme:mall", 1_000));
        assert!(decide(&mut limiter, 2, "acme:mall", 1_000));
        assert!(!decide(&mut limiter, 2, "acme:mall", 1_000));
        // Another instance keeps its own budget.
        assert!(decide(&mut limiter, 2, "other:mall", 1_000));
        // Next window clears the first key.
        assert!(decide(&mut limiter, 2, "acme:mall", 61_000));
    }

    #[test]
    fn disabled_limiter_allows_everything() {
        assert!(allow("nobody", 0));
    }

    #[test]
    fn install_of_zero_leaves_the_gate_off() {
        install_from_rpm(0);
        assert!(allow("nobody", 0));
    }
}
