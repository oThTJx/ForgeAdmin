//! W7-3: idempotent usage recording, quota checks and per-product rate limits.

use forge_module_system::usage::{
    check_quota, check_rate, MemoryUsageStore, QuotaError, UsageEvent, UsageStore,
};

fn event(id: &str, tenant_product_id: &str, metric: &str, amount: u64) -> UsageEvent {
    UsageEvent {
        id: id.to_string(),
        tenant_product_id: tenant_product_id.to_string(),
        metric: metric.to_string(),
        amount,
        occurred_at_unix: 1_000,
    }
}

#[test]
fn replaying_the_same_event_counts_once() {
    let mut store = MemoryUsageStore::default();
    assert!(store.record(event("evt-1", "acme:mall", "ai.tokens", 10)));
    assert!(!store.record(event("evt-1", "acme:mall", "ai.tokens", 10)));
    assert_eq!(store.total("acme:mall", "ai.tokens"), 10);
}

#[test]
fn usage_is_isolated_per_tenant_product() {
    let mut store = MemoryUsageStore::default();
    store.record(event("evt-1", "acme:mall", "ai.tokens", 10));
    store.record(event("evt-2", "other:mall", "ai.tokens", 7));
    assert_eq!(store.total("acme:mall", "ai.tokens"), 10);
    assert_eq!(store.total("other:mall", "ai.tokens"), 7);
    // The same event id under another instance is a different event.
    assert!(store.record(event("evt-1", "other:mall", "ai.tokens", 1)));
}

#[test]
fn quota_exceeded_reports_limit_and_used() {
    let mut store = MemoryUsageStore::default();
    store.record(event("evt-1", "acme:mall", "ai.tokens", 80));
    let usage = store.usage_map("acme:mall");
    let quotas = std::collections::BTreeMap::from([("ai.tokens".to_string(), 100)]);

    assert!(check_quota(&quotas, "ai.tokens", 20, &usage).is_ok());
    assert_eq!(
        check_quota(&quotas, "ai.tokens", 21, &usage),
        Err(QuotaError::QuotaExceeded {
            metric: "ai.tokens".to_string(),
            limit: 100,
            used: 80,
        })
    );
    // Unmetered metrics are unconstrained.
    assert!(check_quota(&quotas, "storage.bytes", u64::MAX, &usage).is_ok());
}

#[test]
fn rate_limit_is_per_product_and_window_based() {
    let mut window = (0_u64, 0_u32);
    for _ in 0..3 {
        assert!(check_rate(&mut window, 1_000, 3).is_ok());
    }
    assert_eq!(
        check_rate(&mut window, 1_000, 3),
        Err(QuotaError::RateLimited { limit: 3 })
    );
    // A new window resets the counter.
    assert!(check_rate(&mut window, 61_000, 3).is_ok());
}
