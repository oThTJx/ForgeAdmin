//! Background + Agent + Observability conformance (Plan 05 Task 11).
//!
//! Suites accept adapter factories and return structured [`ConformanceReport`]
//! evidence for CI.

mod agent;
mod jobs;
mod module;
mod observability;

pub use agent::run_agent_conformance;
pub use jobs::{memory_job_queue, run_job_conformance};
pub use module::{
    assert_module_conformance, check_module_conformance, ModuleConformanceError,
    ModuleConformanceInput, CODE_BUILD, CODE_CAPABILITY, CODE_CONTRIBUTION, CODE_CYCLE, CODE_SEAM,
    CODE_SHUTDOWN,
};
pub use observability::run_observability_conformance;

use serde::{Deserialize, Serialize};

/// One named check inside a suite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConformanceCheck {
    pub name: String,
    pub passed: bool,
    pub detail: String,
}

/// Structured evidence returned by each suite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConformanceReport {
    pub suite: String,
    pub adapter: String,
    pub checks: Vec<ConformanceCheck>,
}

impl ConformanceReport {
    pub fn new(suite: impl Into<String>, adapter: impl Into<String>) -> Self {
        Self {
            suite: suite.into(),
            adapter: adapter.into(),
            checks: Vec::new(),
        }
    }

    pub fn check(&mut self, name: impl Into<String>, passed: bool, detail: impl Into<String>) {
        self.checks.push(ConformanceCheck {
            name: name.into(),
            passed,
            detail: detail.into(),
        });
    }

    pub fn all_passed(&self) -> bool {
        !self.checks.is_empty() && self.checks.iter().all(|c| c.passed)
    }

    pub fn assert_passed(&self) {
        assert!(
            self.all_passed(),
            "conformance failed: {}",
            serde_json::to_string_pretty(self).unwrap_or_else(|_| format!("{self:?}"))
        );
    }
}
