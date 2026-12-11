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

/// Record a job enqueue when Metrics is installed. Callers must pass a bounded
/// `job` label (registered name or `"unknown"`).
pub fn record_job_enqueued(job: &str) {
    if let Some(metrics) = INSTALLED.get() {
        metrics.record_job_enqueued(job);
    }
}

/// Record a job start when Metrics is installed. Callers must pass a bounded
/// `job` label (registered name or `"unknown"`).
pub fn record_job_started(job: &str) {
    if let Some(metrics) = INSTALLED.get() {
        metrics.record_job_started(job);
    }
}

/// Record a job finish when Metrics is installed.
pub fn record_job_finished(job: &str, outcome: &str, duration: Duration) {
    if let Some(metrics) = INSTALLED.get() {
        metrics.record_job_finished(job, outcome, duration);
    }
}

/// Publish queue backlog gauges when Metrics is installed.
pub fn set_jobs_backlog(pending: u64, running: u64, delayed: u64, dead: u64) {
    if let Some(metrics) = INSTALLED.get() {
        metrics.set_jobs_backlog(pending, running, delayed, dead);
    }
}

/// Publish oldest-pending age when Metrics is installed.
pub fn set_oldest_pending_seconds(secs: f64) {
    if let Some(metrics) = INSTALLED.get() {
        metrics.set_oldest_pending_seconds(secs);
    }
}

/// Publish schedule lag for a known schedule id when Metrics is installed.
pub fn set_schedule_lag_seconds(schedule_id: &str, lag: f64) {
    if let Some(metrics) = INSTALLED.get() {
        metrics.set_schedule_lag_seconds(schedule_id, lag);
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

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct JobOutcomeKey {
    job: String,
    outcome: String,
}

/// Process-wide request metrics.
pub struct Metrics {
    started: Instant,
    inflight: AtomicU64,
    series: Mutex<BTreeMap<Key, Series>>,
    capability_calls: Mutex<BTreeMap<CapabilityKey, u64>>,
    domain_failures: Mutex<BTreeMap<String, u64>>,
    domain_events: Mutex<BTreeMap<(String, String), u64>>,
    job_enqueued: Mutex<BTreeMap<String, u64>>,
    job_started: Mutex<BTreeMap<String, u64>>,
    job_finished: Mutex<BTreeMap<JobOutcomeKey, u64>>,
    job_duration: Mutex<BTreeMap<String, Series>>,
    jobs_backlog: Mutex<BTreeMap<String, u64>>,
    oldest_pending_seconds: Mutex<f64>,
    schedule_lag_seconds: Mutex<BTreeMap<String, f64>>,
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
            job_enqueued: Mutex::new(BTreeMap::new()),
            job_started: Mutex::new(BTreeMap::new()),
            job_finished: Mutex::new(BTreeMap::new()),
            job_duration: Mutex::new(BTreeMap::new()),
            jobs_backlog: Mutex::new(BTreeMap::from([
                ("pending".into(), 0),
                ("running".into(), 0),
                ("delayed".into(), 0),
                ("dead".into(), 0),
            ])),
            oldest_pending_seconds: Mutex::new(0.0),
            schedule_lag_seconds: Mutex::new(BTreeMap::new()),
        }
    }

    fn bounded_job_label(job: &str) -> String {
        let trimmed = job.trim();
        if trimmed.is_empty() || trimmed.contains('{') || trimmed.contains('"') {
            "unknown".into()
        } else {
            trimmed.to_string()
        }
    }

    fn bounded_schedule_label(schedule_id: &str) -> Option<String> {
        let trimmed = schedule_id.trim();
        if trimmed.is_empty() || trimmed.contains('{') || trimmed.contains('"') {
            None
        } else {
            Some(trimmed.to_string())
        }
    }

    pub fn record_job_enqueued(&self, job: &str) {
        let job = Self::bounded_job_label(job);
        let mut guard = self.job_enqueued.lock().unwrap_or_else(|e| e.into_inner());
        *guard.entry(job).or_insert(0) += 1;
    }

    pub fn record_job_started(&self, job: &str) {
        let job = Self::bounded_job_label(job);
        let mut guard = self.job_started.lock().unwrap_or_else(|e| e.into_inner());
        *guard.entry(job).or_insert(0) += 1;
    }

    pub fn record_job_finished(&self, job: &str, outcome: &str, duration: Duration) {
        let job = Self::bounded_job_label(job);
        let outcome = if outcome.trim().is_empty() {
            "unknown".into()
        } else {
            outcome.trim().to_string()
        };
        {
            let mut guard = self
                .job_finished
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            *guard
                .entry(JobOutcomeKey {
                    job: job.clone(),
                    outcome,
                })
                .or_insert(0) += 1;
        }
        let seconds = duration.as_secs_f64();
        let mut guard = self
            .job_duration
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let series = guard.entry(job).or_default();
        series.count += 1;
        series.sum_seconds += seconds;
        if let Some(i) = BUCKETS.iter().position(|bound| seconds <= *bound) {
            series.buckets[i] += 1;
        }
    }

    pub fn set_jobs_backlog(&self, pending: u64, running: u64, delayed: u64, dead: u64) {
        let mut guard = self.jobs_backlog.lock().unwrap_or_else(|e| e.into_inner());
        guard.insert("pending".into(), pending);
        guard.insert("running".into(), running);
        guard.insert("delayed".into(), delayed);
        guard.insert("dead".into(), dead);
    }

    pub fn set_oldest_pending_seconds(&self, secs: f64) {
        *self
            .oldest_pending_seconds
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = secs.max(0.0);
    }

    pub fn set_schedule_lag_seconds(&self, schedule_id: &str, lag: f64) {
        let Some(id) = Self::bounded_schedule_label(schedule_id) else {
            return;
        };
        let mut guard = self
            .schedule_lag_seconds
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard.insert(id, lag.max(0.0));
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

        out.push_str("# HELP forge_jobs_enqueued_total Jobs accepted onto the queue\n");
        out.push_str("# TYPE forge_jobs_enqueued_total counter\n");
        let enqueued = self.job_enqueued.lock().unwrap_or_else(|e| e.into_inner());
        for (job, count) in enqueued.iter() {
            let _ = writeln!(
                out,
                "forge_jobs_enqueued_total{{job=\"{}\"}} {}",
                escape(job),
                count
            );
        }
        out.push_str("# HELP forge_jobs_started_total Job deliveries started\n");
        out.push_str("# TYPE forge_jobs_started_total counter\n");
        let started = self.job_started.lock().unwrap_or_else(|e| e.into_inner());
        for (job, count) in started.iter() {
            let _ = writeln!(
                out,
                "forge_jobs_started_total{{job=\"{}\"}} {}",
                escape(job),
                count
            );
        }
        out.push_str("# HELP forge_jobs_finished_total Job deliveries finished\n");
        out.push_str("# TYPE forge_jobs_finished_total counter\n");
        let finished = self.job_finished.lock().unwrap_or_else(|e| e.into_inner());
        for (key, count) in finished.iter() {
            let _ = writeln!(
                out,
                "forge_jobs_finished_total{{job=\"{}\",outcome=\"{}\"}} {}",
                escape(&key.job),
                escape(&key.outcome),
                count
            );
        }
        out.push_str("# HELP forge_jobs_duration_seconds Job handler duration\n");
        out.push_str("# TYPE forge_jobs_duration_seconds histogram\n");
        let durations = self.job_duration.lock().unwrap_or_else(|e| e.into_inner());
        for (job, series) in durations.iter() {
            let mut cumulative = 0u64;
            for (i, bound) in BUCKETS.iter().enumerate() {
                cumulative += series.buckets[i];
                let _ = writeln!(
                    out,
                    "forge_jobs_duration_seconds_bucket{{job=\"{}\",le=\"{bound}\"}} {cumulative}",
                    escape(job)
                );
            }
            let _ = writeln!(
                out,
                "forge_jobs_duration_seconds_bucket{{job=\"{}\",le=\"+Inf\"}} {}",
                escape(job),
                series.count
            );
            let _ = writeln!(
                out,
                "forge_jobs_duration_seconds_sum{{job=\"{}\"}} {:.6}",
                escape(job),
                series.sum_seconds
            );
            let _ = writeln!(
                out,
                "forge_jobs_duration_seconds_count{{job=\"{}\"}} {}",
                escape(job),
                series.count
            );
        }
        out.push_str("# HELP forge_jobs_backlog Queue depth by state\n");
        out.push_str("# TYPE forge_jobs_backlog gauge\n");
        let backlog = self.jobs_backlog.lock().unwrap_or_else(|e| e.into_inner());
        for (state, count) in backlog.iter() {
            let _ = writeln!(
                out,
                "forge_jobs_backlog{{state=\"{}\"}} {}",
                escape(state),
                count
            );
        }
        out.push_str("# HELP forge_jobs_oldest_pending_seconds Age of oldest due pending job\n");
        out.push_str("# TYPE forge_jobs_oldest_pending_seconds gauge\n");
        let oldest = *self
            .oldest_pending_seconds
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let _ = writeln!(out, "forge_jobs_oldest_pending_seconds {oldest:.3}");
        out.push_str("# HELP forge_jobs_schedule_lag_seconds Overdue seconds for known schedules\n");
        out.push_str("# TYPE forge_jobs_schedule_lag_seconds gauge\n");
        let lags = self
            .schedule_lag_seconds
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        for (schedule_id, lag) in lags.iter() {
            let _ = writeln!(
                out,
                "forge_jobs_schedule_lag_seconds{{schedule_id=\"{}\"}} {lag:.3}",
                escape(schedule_id)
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

    #[test]
    fn jobs_metrics_collapse_unsafe_job_label() {
        let metrics = Metrics::new();
        metrics.record_job_finished("not\"registered", "succeeded", Duration::from_millis(3));
        let text = metrics.render();
        assert!(text.contains("job=\"unknown\""));
        assert!(!text.contains("not\\\"registered"));
        assert!(text.contains("forge_jobs_finished_total{job=\"unknown\",outcome=\"succeeded\"} 1"));
    }
}
