//! Enqueue options for unique / priority / delayed jobs.

use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// Higher values are claimed before lower ones among available jobs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct JobPriority(pub i32);

impl From<i32> for JobPriority {
    fn from(value: i32) -> Self {
        Self(value)
    }
}

/// Options passed to queue `enqueue_with` adapters.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EnqueueOptions {
    /// `0` keeps the priority already set on the envelope.
    pub priority: JobPriority,
    /// When set, the job is not claimable until this Unix epoch millisecond.
    #[serde(default)]
    pub available_at_ms: Option<u64>,
    /// When set, at most one matching active (pending or running) job may exist.
    /// `None` keeps a `unique_key` already set on the envelope.
    #[serde(default)]
    pub unique_key: Option<String>,
    /// Optional caller-supplied idempotency / correlation id (persisted, not unique by itself).
    /// `None` keeps an `enqueue_id` already set on the envelope.
    #[serde(default)]
    pub enqueue_id: Option<String>,
    /// Retained for source compatibility. Active-key uniqueness is unconditional:
    /// a running job blocks a new enqueue with the same key whether this is set
    /// or not.
    #[serde(default)]
    pub dedupe_running: bool,
}

impl EnqueueOptions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn priority(mut self, priority: impl Into<JobPriority>) -> Self {
        self.priority = priority.into();
        self
    }

    pub fn available_at(mut self, at: SystemTime) -> Self {
        let ms = at
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        self.available_at_ms = Some(ms);
        self
    }

    pub fn available_at_ms(mut self, ms: u64) -> Self {
        self.available_at_ms = Some(ms);
        self
    }

    pub fn unique_key(mut self, key: impl Into<String>) -> Self {
        self.unique_key = Some(key.into());
        self
    }

    pub fn enqueue_id(mut self, id: impl Into<String>) -> Self {
        self.enqueue_id = Some(id.into());
        self
    }

    pub fn dedupe_running(mut self) -> Self {
        self.dedupe_running = true;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum EnqueueResult {
    Enqueued {
        job_id: String,
    },
    /// A matching job is already active: it may be pending **or running**.
    AlreadyPending {
        job_id: String,
    },
}

impl EnqueueResult {
    pub fn job_id(&self) -> &str {
        match self {
            Self::Enqueued { job_id } | Self::AlreadyPending { job_id } => job_id,
        }
    }

    pub fn is_enqueued(&self) -> bool {
        matches!(self, Self::Enqueued { .. })
    }
}
