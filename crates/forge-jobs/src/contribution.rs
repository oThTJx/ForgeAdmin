use crate::job::{JobDefinition, JobHandler, JobRegistry};
use std::sync::Arc;

/// Module contribution — Capability-side only (ADR-004/011).
#[derive(Default)]
pub struct JobContribution {
    pub jobs: Vec<(JobDefinition, Arc<dyn JobHandler>)>,
}

impl JobContribution {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn job(mut self, def: JobDefinition, handler: Arc<dyn JobHandler>) -> Self {
        self.jobs.push((def, handler));
        self
    }

    pub fn merge(mut self, other: JobContribution) -> Self {
        self.jobs.extend(other.jobs);
        self
    }

    pub fn into_registry(self) -> JobRegistry {
        let mut reg = JobRegistry::new();
        for (def, handler) in self.jobs {
            reg.register(def, handler);
        }
        reg
    }
}
