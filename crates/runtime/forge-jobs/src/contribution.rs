//! Module contribution slot for job definitions + handlers (ADR-021).

use crate::job::{JobDefinition, JobHandler};
use std::sync::Arc;

pub struct JobHandlerEntry {
    pub definition: JobDefinition,
    pub handler: Arc<dyn JobHandler>,
}

/// Jobs a Module registers; the Profile host installs them into [`crate::JobRegistry`].
#[derive(Default)]
pub struct JobHandlerContribution {
    pub entries: Vec<JobHandlerEntry>,
}

impl JobHandlerContribution {
    pub fn single(definition: JobDefinition, handler: Arc<dyn JobHandler>) -> Self {
        Self {
            entries: vec![JobHandlerEntry {
                definition,
                handler,
            }],
        }
    }

    pub fn merge(&mut self, other: Self) {
        self.entries.extend(other.entries);
    }
}
