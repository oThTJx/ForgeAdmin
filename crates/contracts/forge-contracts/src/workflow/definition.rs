//! Engine-neutral workflow and activity definitions.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

/// How an activity tolerates redelivery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IdempotencyClass {
    /// Must never be retried; engine rejects retry policies.
    None,
    /// Safe under at-least-once delivery.
    AtLeastOnce,
    /// Caller-managed exactly-once keys (stronger than at-least-once).
    ExactlyOnce,
}

/// Declared side-effect unit executed outside deterministic workflow code.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActivityDefinition {
    pub name: String,
    pub idempotency: IdempotencyClass,
    /// When true, the engine may redeliver on failure / worker crash.
    pub retry_enabled: bool,
    pub max_attempts: u32,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

impl ActivityDefinition {
    pub fn new(name: impl Into<String>, idempotency: IdempotencyClass) -> Self {
        Self {
            name: name.into(),
            idempotency,
            retry_enabled: false,
            max_attempts: 1,
            timeout_ms: None,
        }
    }

    pub fn with_retry(mut self, max_attempts: u32) -> Self {
        self.retry_enabled = max_attempts > 1;
        self.max_attempts = max_attempts.max(1);
        self
    }

    pub fn validate(&self) -> Result<(), WorkflowContractError> {
        if self.name.is_empty() {
            return Err(WorkflowContractError::InvalidActivityName(
                self.name.clone(),
            ));
        }
        if self.retry_enabled && self.idempotency == IdempotencyClass::None {
            return Err(WorkflowContractError::NonIdempotentRetry(self.name.clone()));
        }
        if self.max_attempts == 0 {
            return Err(WorkflowContractError::InvalidMaxAttempts(self.name.clone()));
        }
        Ok(())
    }
}

/// Durable workflow type registered with an engine adapter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowDefinition {
    pub id: String,
    pub task_queue: String,
    #[serde(default)]
    pub activities: Vec<ActivityDefinition>,
    /// Optional JSON schema hint for start input (opaque to the engine).
    #[serde(default)]
    pub input_schema: Option<Value>,
}

impl WorkflowDefinition {
    pub fn new(id: impl Into<String>, task_queue: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            task_queue: task_queue.into(),
            activities: Vec::new(),
            input_schema: None,
        }
    }

    pub fn activity(mut self, activity: ActivityDefinition) -> Self {
        self.activities.push(activity);
        self
    }

    pub fn validate(&self) -> Result<(), WorkflowContractError> {
        if self.id.is_empty() {
            return Err(WorkflowContractError::InvalidWorkflowId(self.id.clone()));
        }
        if self.task_queue.is_empty() {
            return Err(WorkflowContractError::InvalidTaskQueue(self.id.clone()));
        }
        for activity in &self.activities {
            activity.validate()?;
        }
        Ok(())
    }

    pub fn activity_named(&self, name: &str) -> Option<&ActivityDefinition> {
        self.activities.iter().find(|a| a.name == name)
    }
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum WorkflowContractError {
    #[error("invalid workflow id `{0}`")]
    InvalidWorkflowId(String),
    #[error("workflow `{0}` has an empty task queue")]
    InvalidTaskQueue(String),
    #[error("invalid activity name `{0}`")]
    InvalidActivityName(String),
    #[error("activity `{0}` enables retry without an idempotency class")]
    NonIdempotentRetry(String),
    #[error("activity `{0}` max_attempts must be >= 1")]
    InvalidMaxAttempts(String),
}
