//! Liveness / readiness probes (ADR-022).

use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum HealthStatus {
    Ok,
    Degraded,
    Down,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct HealthCheck {
    pub name: String,
    pub status: HealthStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl HealthCheck {
    pub fn ok(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            status: HealthStatus::Ok,
            detail: None,
        }
    }

    pub fn down(name: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            status: HealthStatus::Down,
            detail: Some(detail.into()),
        }
    }

    pub fn degraded(name: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            status: HealthStatus::Degraded,
            detail: Some(detail.into()),
        }
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct HealthReport {
    pub status: HealthStatus,
    pub checks: Vec<HealthCheck>,
}

impl HealthReport {
    pub fn ok() -> Self {
        Self {
            status: HealthStatus::Ok,
            checks: Vec::new(),
        }
    }

    pub fn from_checks(checks: Vec<HealthCheck>) -> Self {
        let status = if checks.iter().any(|c| c.status == HealthStatus::Down) {
            HealthStatus::Down
        } else if checks.iter().any(|c| c.status == HealthStatus::Degraded) {
            HealthStatus::Degraded
        } else {
            HealthStatus::Ok
        };
        Self { status, checks }
    }

    pub fn http_status(&self) -> http::StatusCode {
        match self.status {
            HealthStatus::Ok | HealthStatus::Degraded => http::StatusCode::OK,
            HealthStatus::Down => http::StatusCode::SERVICE_UNAVAILABLE,
        }
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ReadyReport {
    pub ready: bool,
}

impl ReadyReport {
    pub fn http_status(&self) -> http::StatusCode {
        if self.ready {
            http::StatusCode::OK
        } else {
            http::StatusCode::SERVICE_UNAVAILABLE
        }
    }
}

/// Process-wide live / ready flags used by HTTP probes and Harness boot.
#[derive(Clone, Debug, Default)]
pub struct ProbeGate {
    live: Arc<AtomicBool>,
    ready: Arc<AtomicBool>,
}

impl ProbeGate {
    pub fn new() -> Self {
        Self {
            live: Arc::new(AtomicBool::new(true)),
            ready: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn set_live(&self, value: bool) {
        self.live.store(value, Ordering::SeqCst);
    }

    pub fn set_ready(&self, value: bool) {
        self.ready.store(value, Ordering::SeqCst);
    }

    pub fn is_live(&self) -> bool {
        self.live.load(Ordering::SeqCst)
    }

    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::SeqCst)
    }

    pub fn liveness(&self) -> HealthReport {
        if self.is_live() {
            HealthReport::from_checks(vec![HealthCheck::ok("process")])
        } else {
            HealthReport::from_checks(vec![HealthCheck::down("process", "not live")])
        }
    }

    pub fn readiness(&self) -> ReadyReport {
        ReadyReport {
            ready: self.is_ready(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aggregates_worst_status() {
        let report = HealthReport::from_checks(vec![
            HealthCheck::ok("a"),
            HealthCheck::degraded("b", "slow"),
        ]);
        assert_eq!(report.status, HealthStatus::Degraded);
        assert_eq!(report.http_status(), http::StatusCode::OK);

        let down = HealthReport::from_checks(vec![
            HealthCheck::degraded("b", "slow"),
            HealthCheck::down("db", "unreachable"),
        ]);
        assert_eq!(down.status, HealthStatus::Down);
        assert_eq!(down.http_status(), http::StatusCode::SERVICE_UNAVAILABLE);
    }

    #[test]
    fn probe_gate_defaults() {
        let gate = ProbeGate::new();
        assert!(gate.is_live());
        assert!(!gate.is_ready());
        assert_eq!(gate.liveness().status, HealthStatus::Ok);
        assert!(!gate.readiness().ready);

        gate.set_ready(true);
        assert!(gate.readiness().ready);
        gate.set_live(false);
        assert_eq!(gate.liveness().status, HealthStatus::Down);
    }
}
