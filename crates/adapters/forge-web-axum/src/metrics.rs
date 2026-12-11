//! Prometheus metrics for the HTTP layer (ADR: observability baseline).
//!
//! Labels are bounded: route patterns, HTTP method, status code.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Process-wide metrics handle so Modules / workers can record domain failures
/// without threading `Arc<Metrics>` through every Contribution.
static INSTALLED: OnceLock<Arc<Metrics>> = OnceLock::new();

/// Install the host Metrics instance once (idempotent if already set).
pub fn install_metrics(metrics: Arc<Metrics>) {
    let _ = INSTALLED.set(metrics);
}

/// Record a domain failure when the host has installed Metrics; no-op otherwise.
pub fn record_domain_failure(kind: &str) {
    if let Some(metrics) = INSTALLED.get() {
        metrics.domain_failure(kind);
    }
}

/// Record a bounded domain event outcome when the host has installed Metrics.
pub fn record_domain_event(kind: &str, outcome: &str) {
    if let Some(metrics) = INSTALLED.get() {
        metrics.domain_event(kind, outcome);
    }
}

/// Fixed histogram buckets in seconds.
pub const BUCKETS: [f64; 11] = [
    0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0,
];

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    method: String,
    route: String,
    status: u16,
}

#[derive(Clone, Debug)]
struct Series {
    count: u64,
    sum_seconds: f64,
    buckets: [u64; BUCKETS.len()],
}

impl Default for Series {
    fn default() -> Self {
        Self {
            count: 0,
            sum_seconds: 0.0,
            buckets: [0; BUCKETS.len()],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct CapabilityKey {
    capability: String,
    decision: String,
}

/// Bounded domain-failure kinds (Task 34). Unknown kinds are still counted but
/// operators should stick to the documented set.
pub const DOMAIN_LOGIN: &str = "login";
pub const DOMAIN_DELIVERY: &str = "delivery";
pub const DOMAIN_JOB: &str = "job";
pub const DOMAIN_SCHEDULE: &str = "schedule";
pub const DOMAIN_WEBHOOK: &str = "webhook";

/// Process-wide request metrics.
pub struct Metrics {
    started: Instant,
    inflight: AtomicU64,
    series: Mutex<BTreeMap<Key, Series>>,
    capability_calls: Mutex<BTreeMap<CapabilityKey, u64>>,
    domain_failures: Mutex<BTreeMap<String, u64>>,
    domain_events: Mutex<BTreeMap<(String, String), u64>>,
}

impl Default for Metrics {
    fn default() -> Self {
        Self::new()
    }
}

impl Metrics {
    pub fn new() -> Self {
        Self {
            started: Instant::now(),
            inflight: AtomicU64::new(0),
            series: Mutex::new(BTreeMap::new()),
            capability_calls: Mutex::new(BTreeMap::new()),
            domain_failures: Mutex::new(BTreeMap::from([
                (DOMAIN_LOGIN.into(), 0),
                (DOMAIN_DELIVERY.into(), 0),
                (DOMAIN_JOB.into(), 0),
                (DOMAIN_WEBHOOK.into(), 0),
            ])),
            domain_events: Mutex::new(BTreeMap::new()),
        }
    }

    /// Increment a domain failure counter (`login` / `delivery` / `job` / `webhook`).
    pub fn domain_failure(&self, kind: &str) {
        let mut guard = self
            .domain_failures
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guard.entry(kind.to_string()).or_insert(0) += 1;
    }

    /// Increment a bounded `(kind, outcome)` domain event counter.
    pub fn domain_event(&self, kind: &str, outcome: &str) {
        let key = (kind.to_string(), outcome.to_string());
        let mut guard = self.domain_events.lock().unwrap_or_else(|e| e.into_inner());
        *guard.entry(key).or_insert(0) += 1;
    }

    /// Record one capability invocation decision (`allow` / `deny`). Registered once.
    pub fn capability_call(&self, capability: &str, decision: &str) {
        let key = CapabilityKey {
            capability: capability.to_string(),
            decision: decision.to_string(),
        };
        let mut guard = self
            .capability_calls
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guard.entry(key).or_insert(0) += 1;
    }

    pub fn request_started(&self) {
        self.inflight.fetch_add(1, Ordering::Relaxed);
    }

    pub fn request_finished(&self, method: &str, route: &str, status: u16, elapsed: Duration) {
        self.inflight.fetch_sub(1, Ordering::Relaxed);
        let seconds = elapsed.as_secs_f64();
        let key = Key {
            method: method.to_string(),
            route: route.to_string(),
            status,
        };
        let mut guard = self.series.lock().unwrap_or_else(|e| e.into_inner());
        let series = guard.entry(key).or_default();
        series.count += 1;
        series.sum_seconds += seconds;
        // Exclusive bucket: only the first bound that covers the sample, so the
        // rendered histogram can accumulate.
        if let Some(i) = BUCKETS.iter().position(|bound| seconds <= *bound) {
            series.buckets[i] += 1;
        }
    }

    pub fn uptime_seconds(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// Prometheus text exposition (version 0.0.4).
    pub fn render(&self) -> String {
        let mut out = String::with_capacity(4096);
        out.push_str("# HELP forge_process_uptime_seconds Seconds since process start\n");
        out.push_str("# TYPE forge_process_uptime_seconds gauge\n");
        let _ = writeln!(
            out,
            "forge_process_uptime_seconds {:.3}",
            self.uptime_seconds()
        );
        out.push_str("# HELP forge_http_requests_in_flight Requests currently being served\n");
        out.push_str("# TYPE forge_http_requests_in_flight gauge\n");
        let _ = writeln!(
            out,
            "forge_http_requests_in_flight {}",
            self.inflight.load(Ordering::Relaxed)
        );
        out.push_str("# HELP forge_http_requests_total HTTP requests by route and status\n");
        out.push_str("# TYPE forge_http_requests_total counter\n");

        let guard = self.series.lock().unwrap_or_else(|e| e.into_inner());
        for (key, series) in guard.iter() {
            let labels = labels(&key.method, &key.route);
            let _ = writeln!(
                out,
                "forge_http_requests_total{{{labels},status=\"{}\"}} {}",
                key.status, series.count
            );
        }

        out.push_str("# HELP forge_capability_calls_total Capability invocations by decision\n");
        out.push_str("# TYPE forge_capability_calls_total counter\n");
        let cap = self
            .capability_calls
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        for (key, count) in cap.iter() {
            let _ = writeln!(
                out,
                "forge_capability_calls_total{{capability=\"{}\",decision=\"{}\"}} {}",
                escape(&key.capability),
                escape(&key.decision),
                count
            );
        }

        out.push_str(
            "# HELP forge_domain_failures_total Domain failure events (login/delivery/job/webhook)\n",
        );
        out.push_str("# TYPE forge_domain_failures_total counter\n");
        let domain = self
            .domain_failures
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        for (kind, count) in domain.iter() {
            let _ = writeln!(
                out,
                "forge_domain_failures_total{{kind=\"{}\"}} {}",
                escape(kind),
                count
            );
        }
        out.push_str(
            "# HELP forge_domain_events_total Bounded domain events by kind and outcome\n",
        );
        out.push_str("# TYPE forge_domain_events_total counter\n");
        let events = self.domain_events.lock().unwrap_or_else(|e| e.into_inner());
        for ((kind, outcome), count) in events.iter() {
            let _ = writeln!(
                out,
                "forge_domain_events_total{{kind=\"{}\",outcome=\"{}\"}} {}",
                escape(kind),
                escape(outcome),
                count
            );
        }

        out.push_str(
            "# HELP forge_http_request_duration_seconds HTTP request latency\n\
             # TYPE forge_http_request_duration_seconds histogram\n",
        );
        for (key, series) in guard.iter() {
            let labels = labels(&key.method, &key.route);
            let mut cumulative = 0u64;
            for (i, bound) in BUCKETS.iter().enumerate() {
                cumulative += series.buckets[i];
                let _ = writeln!(
                    out,
                    "forge_http_request_duration_seconds_bucket{{{labels},le=\"{bound}\"}} {cumulative}"
                );
            }
            let _ = writeln!(
                out,
                "forge_http_request_duration_seconds_bucket{{{labels},le=\"+Inf\"}} {}",
                series.count
            );
            let _ = writeln!(
                out,
                "forge_http_request_duration_seconds_sum{{{labels}}} {:.6}",
                series.sum_seconds
            );
            let _ = writeln!(
                out,
                "forge_http_request_duration_seconds_count{{{labels}}} {}",
                series.count
            );
        }
        out
    }
}

fn labels(method: &str, route: &str) -> String {
    format!("method=\"{}\",route=\"{}\"", escape(method), escape(route))
}

fn escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_counts_and_histogram_are_cumulative() {
        let metrics = Metrics::new();
        metrics.request_started();
        metrics.request_finished("GET", "/admin/users", 200, Duration::from_millis(3));
        metrics.request_started();
        metrics.request_finished("GET", "/admin/users", 200, Duration::from_millis(120));

        let text = metrics.render();
        assert!(text.contains(
            "forge_http_requests_total{method=\"GET\",route=\"/admin/users\",status=\"200\"} 2"
        ));
        assert!(text.contains(
            "forge_http_request_duration_seconds_bucket{method=\"GET\",route=\"/admin/users\",le=\"0.005\"} 1"
        ));
        assert!(text.contains(
            "forge_http_request_duration_seconds_bucket{method=\"GET\",route=\"/admin/users\",le=\"0.25\"} 2"
        ));
        assert!(text.contains("forge_http_requests_in_flight 0"));
    }

    #[test]
    fn labels_are_escaped() {
        let metrics = Metrics::new();
        metrics.request_started();
        metrics.request_finished("GET", "/a\"b\\c", 200, Duration::from_millis(1));
        let text = metrics.render();
        assert!(text.contains("route=\"/a\\\"b\\\\c\""), "{text}");
    }

    #[test]
    fn domain_failure_counters_render() {
        let metrics = Metrics::new();
        metrics.domain_failure(DOMAIN_LOGIN);
        metrics.domain_failure(DOMAIN_WEBHOOK);
        metrics.domain_failure(DOMAIN_WEBHOOK);
        let text = metrics.render();
        assert!(text.contains("forge_domain_failures_total{kind=\"login\"} 1"));
        assert!(text.contains("forge_domain_failures_total{kind=\"webhook\"} 2"));
        assert!(text.contains("forge_domain_failures_total{kind=\"delivery\"} 0"));
        assert!(text.contains("forge_domain_failures_total{kind=\"job\"} 0"));
    }

    #[test]
    fn domain_event_counters_render_bounded_kind_and_outcome() {
        let metrics = Metrics::new();
        metrics.domain_event("payment", "created");
        metrics.domain_event("payment", "created");
        metrics.domain_event("payment", "provider_error");
        let text = metrics.render();
        assert!(text.contains("forge_domain_events_total{kind=\"payment\",outcome=\"created\"} 2"));
        assert!(text
            .contains("forge_domain_events_total{kind=\"payment\",outcome=\"provider_error\"} 1"));
    }
}
