//! Usage metering, quota checks and per-product rate limits (W7-3).
//!
//! Recording is idempotent on `(tenant_product_id, event_id)`, so a retried
//! delivery never double-bills. Quota maths is pure so callers can dry-run.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageEvent {
    pub id: String,
    pub tenant_product_id: String,
    pub metric: String,
    pub amount: u64,
    pub occurred_at_unix: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuotaError {
    QuotaExceeded {
        metric: String,
        limit: u64,
        used: u64,
    },
    RateLimited {
        limit: u32,
    },
}

impl QuotaError {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::QuotaExceeded { .. } => "quota_exceeded",
            Self::RateLimited { .. } => "rate_limited",
        }
    }
}

pub trait UsageStore {
    /// Returns `false` when the event was already recorded (replay).
    fn record(&mut self, event: UsageEvent) -> bool;
    fn total(&self, tenant_product_id: &str, metric: &str) -> u64;
    fn usage_map(&self, tenant_product_id: &str) -> BTreeMap<String, u64>;
}

#[derive(Debug, Default)]
pub struct MemoryUsageStore {
    seen: BTreeSet<(String, String)>,
    totals: BTreeMap<(String, String), u64>,
}

impl UsageStore for MemoryUsageStore {
    fn record(&mut self, event: UsageEvent) -> bool {
        let key = (event.tenant_product_id.clone(), event.id.clone());
        if !self.seen.insert(key) {
            return false;
        }
        let metric_key = (event.tenant_product_id.clone(), event.metric.clone());
        let total = self.totals.entry(metric_key).or_default();
        *total = total.saturating_add(event.amount);
        true
    }

    fn total(&self, tenant_product_id: &str, metric: &str) -> u64 {
        self.totals
            .get(&(tenant_product_id.to_string(), metric.to_string()))
            .copied()
            .unwrap_or(0)
    }

    fn usage_map(&self, tenant_product_id: &str) -> BTreeMap<String, u64> {
        self.totals
            .iter()
            .filter(|((id, _), _)| id == tenant_product_id)
            .map(|((_, metric), total)| (metric.clone(), *total))
            .collect()
    }
}

/// Reject the pending amount when it would exceed the metric's limit.
pub fn check_quota(
    quotas: &BTreeMap<String, u64>,
    metric: &str,
    pending: u64,
    usage: &BTreeMap<String, u64>,
) -> Result<(), QuotaError> {
    let Some(limit) = quotas.get(metric).copied() else {
        return Ok(());
    };
    let used = usage.get(metric).copied().unwrap_or(0);
    if used.saturating_add(pending) > limit {
        return Err(QuotaError::QuotaExceeded {
            metric: metric.to_string(),
            limit,
            used,
        });
    }
    Ok(())
}

/// Fixed 60-second window counter per product.
///
/// `(window_start_unix, used_in_window)` is caller-owned so the check stays
/// cheap and testable.
pub fn check_rate(
    window: &mut (u64, u32),
    now_unix: u64,
    limit_per_minute: u32,
) -> Result<(), QuotaError> {
    if now_unix.saturating_sub(window.0) >= 60 {
        *window = (now_unix, 0);
    }
    if window.1 >= limit_per_minute {
        return Err(QuotaError::RateLimited {
            limit: limit_per_minute,
        });
    }
    window.1 += 1;
    Ok(())
}

/// Per-tenant-product rate limiter (fixed 60 s windows).
#[derive(Debug, Default)]
pub struct RateLimiter {
    windows: BTreeMap<String, (u64, u32)>,
}

/// Where metered events go (AI tokens, stored bytes, sent messages).
pub trait UsageSink: Send + Sync {
    fn record(&self, event: UsageEvent);
}

static GLOBAL_SINK: std::sync::OnceLock<std::sync::Arc<dyn UsageSink>> = std::sync::OnceLock::new();

/// Install the process-wide sink once (called during host assembly).
pub fn install_global_sink(sink: std::sync::Arc<dyn UsageSink>) -> bool {
    GLOBAL_SINK.set(sink).is_ok()
}

/// Emit one metered event; returns `false` when no sink is installed yet.
pub fn emit(event: UsageEvent) -> bool {
    match GLOBAL_SINK.get() {
        Some(sink) => {
            sink.record(event);
            true
        }
        None => false,
    }
}

#[derive(Debug, Default)]
pub struct MemoryUsageSink {
    events: std::sync::Mutex<Vec<UsageEvent>>,
}

impl MemoryUsageSink {
    pub fn events(&self) -> Vec<UsageEvent> {
        self.events.lock().expect("usage sink").clone()
    }
}

impl UsageSink for MemoryUsageSink {
    fn record(&self, event: UsageEvent) {
        self.events.lock().expect("usage sink").push(event);
    }
}

/// Admission check for one metered request: quota first, then rate.
pub struct QuotaGuard {
    pub tenant_product_id: String,
    pub quotas: BTreeMap<String, u64>,
    pub usage: BTreeMap<String, u64>,
    pub limiter: RateLimiter,
}

impl QuotaGuard {
    pub fn new(tenant_product_id: impl Into<String>, quotas: BTreeMap<String, u64>) -> Self {
        Self {
            tenant_product_id: tenant_product_id.into(),
            quotas,
            usage: BTreeMap::new(),
            limiter: RateLimiter::default(),
        }
    }

    /// `rate_limit_per_minute == None` disables rate limiting for the call.
    pub fn admit(
        &mut self,
        metric: &str,
        pending: u64,
        now_unix: u64,
        rate_limit_per_minute: Option<u32>,
    ) -> Result<(), QuotaError> {
        check_quota(&self.quotas, metric, pending, &self.usage)?;
        if let Some(limit) = rate_limit_per_minute {
            self.limiter
                .check(&self.tenant_product_id, now_unix, limit)?;
        }
        Ok(())
    }
}

impl RateLimiter {
    pub fn check(
        &mut self,
        tenant_product_id: &str,
        now_unix: u64,
        limit_per_minute: u32,
    ) -> Result<(), QuotaError> {
        let window = self
            .windows
            .entry(tenant_product_id.to_string())
            .or_insert((0, 0));
        check_rate(window, now_unix, limit_per_minute)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limiter_isolates_products_and_resets_windows() {
        let mut limiter = RateLimiter::default();
        for _ in 0..2 {
            assert!(limiter.check("acme:mall", 1_000, 2).is_ok());
        }
        assert_eq!(
            limiter.check("acme:mall", 1_000, 2),
            Err(QuotaError::RateLimited { limit: 2 })
        );
        // Another product has its own budget.
        assert!(limiter.check("other:mall", 1_000, 2).is_ok());
        // The next window clears the first product.
        assert!(limiter.check("acme:mall", 61_000, 2).is_ok());
    }

    #[test]
    fn global_sink_receives_emitted_events() {
        let sink = std::sync::Arc::new(MemoryUsageSink::default());
        // Another test may have installed a sink first; only assert when we win.
        if install_global_sink(sink.clone()) {
            assert!(emit(UsageEvent {
                id: "global-evt".into(),
                tenant_product_id: "acme:mall".into(),
                metric: "storage.bytes".into(),
                amount: 42,
                occurred_at_unix: 0,
            }));
            assert_eq!(sink.events().len(), 1);
        }
    }

    #[test]
    fn guard_checks_quota_then_rate_and_records_nothing_itself() {
        let mut guard = QuotaGuard::new(
            "acme:mall",
            BTreeMap::from([("ai.tokens".to_string(), 100)]),
        );
        assert!(guard.admit("ai.tokens", 50, 1_000, Some(2)).is_ok());
        assert!(guard.admit("ai.tokens", 50, 1_000, Some(2)).is_ok());
        assert_eq!(
            guard.admit("ai.tokens", 1, 1_000, Some(2)),
            Err(QuotaError::RateLimited { limit: 2 })
        );
        guard.usage.insert("ai.tokens".to_string(), 100);
        assert_eq!(
            guard.admit("ai.tokens", 1, 61_000, Some(2)),
            Err(QuotaError::QuotaExceeded {
                metric: "ai.tokens".into(),
                limit: 100,
                used: 100,
            })
        );

        let sink = MemoryUsageSink::default();
        sink.record(UsageEvent {
            id: "e".into(),
            tenant_product_id: "acme:mall".into(),
            metric: "ai.tokens".into(),
            amount: 5,
            occurred_at_unix: 1_000,
        });
        assert_eq!(sink.events().len(), 1);
    }
}
