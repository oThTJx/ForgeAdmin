//! Host Metrics adapter for [`forge_assistant::AssistantTelemetry`] (Plan D Task D1).
//!
//! Uses the process-wide `forge_web_axum` Metrics install so the Module does not
//! need a second registry or a host-threaded Arc.

use std::sync::Arc;

use forge_assistant::AssistantTelemetry;
use forge_web_axum::{installed_metrics, Metrics};

/// Forwards assistant SLO observations into Prometheus text series.
#[derive(Clone)]
pub struct MetricsTelemetry {
    metrics: Arc<Metrics>,
}

impl MetricsTelemetry {
    pub fn new(metrics: Arc<Metrics>) -> Self {
        Self { metrics }
    }

    /// Bind to the host-installed Metrics handle when present.
    pub fn from_installed() -> Option<Self> {
        installed_metrics().map(Self::new)
    }
}

impl AssistantTelemetry for MetricsTelemetry {
    fn turn_started(&self, outcome: &'static str) {
        self.metrics.assistant_turn_started(outcome);
    }

    fn ttft(&self, seconds: f64) {
        self.metrics.assistant_ttft_seconds(seconds);
    }

    fn event_appended(&self, kind: &'static str) {
        self.metrics.assistant_event_appended(kind);
    }

    fn approval_wait(&self, seconds: f64) {
        self.metrics.assistant_approval_wait_seconds(seconds);
    }

    fn recovery(&self, outcome: &'static str) {
        self.metrics.assistant_recovery(outcome);
    }

    fn terminal(&self, outcome: &'static str) {
        self.metrics.assistant_terminal(outcome);
    }

    fn duplicate_terminal(&self) {
        self.metrics.assistant_terminal_duplicate();
    }

    fn cost(&self, micros: u64) {
        self.metrics.assistant_cost_micros(micros);
    }
}
