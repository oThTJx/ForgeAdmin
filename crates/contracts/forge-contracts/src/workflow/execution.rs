//! Workflow execution DTOs and engine trait (no Temporal types).

use super::definition::WorkflowDefinition;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use thiserror::Error;

/// Lifecycle status exposed to hosts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkflowStatus {
    Running,
    Completed,
    Failed,
    Canceled,
}

/// Opaque handle returned by start / query.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowHandle {
    pub workflow_id: String,
    pub run_id: String,
    pub definition_id: String,
    pub status: WorkflowStatus,
    #[serde(default)]
    pub result: Option<Value>,
    #[serde(default)]
    pub error: Option<String>,
}

/// Start a workflow instance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StartWorkflow {
    pub workflow_id: String,
    pub definition_id: String,
    #[serde(default)]
    pub input: Value,
    #[serde(default)]
    pub search_attributes: BTreeMap<String, Value>,
}

/// External signal delivered to a running workflow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowSignal {
    pub name: String,
    #[serde(default)]
    pub payload: Value,
}

/// Activity dispatch recorded by engines / adapters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActivityInvocation {
    pub activity: String,
    pub attempt: u32,
    #[serde(default)]
    pub input: Value,
    #[serde(default)]
    pub idempotency_key: Option<String>,
}

pub type WorkflowFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, WorkflowError>> + Send + 'a>>;

/// Engine-neutral durable workflow driver.
pub trait WorkflowEngine: Send + Sync {
    fn register(&self, definition: WorkflowDefinition) -> Result<(), WorkflowError>;

    fn start<'a>(&'a self, request: StartWorkflow) -> WorkflowFuture<'a, WorkflowHandle>;

    fn status<'a>(&'a self, workflow_id: &'a str) -> WorkflowFuture<'a, WorkflowHandle>;

    fn signal<'a>(
        &'a self,
        workflow_id: &'a str,
        signal: WorkflowSignal,
    ) -> WorkflowFuture<'a, WorkflowHandle>;

    fn cancel<'a>(&'a self, workflow_id: &'a str) -> WorkflowFuture<'a, WorkflowHandle>;

    fn complete<'a>(
        &'a self,
        workflow_id: &'a str,
        result: Value,
    ) -> WorkflowFuture<'a, WorkflowHandle>;

    fn fail<'a>(
        &'a self,
        workflow_id: &'a str,
        error: String,
    ) -> WorkflowFuture<'a, WorkflowHandle>;

    /// Schedule / record an activity attempt (used by conformance tests).
    fn invoke_activity<'a>(
        &'a self,
        workflow_id: &'a str,
        invocation: ActivityInvocation,
    ) -> WorkflowFuture<'a, ActivityInvocation>;
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum WorkflowError {
    #[error(transparent)]
    Contract(#[from] super::definition::WorkflowContractError),
    #[error("workflow definition `{0}` is not registered")]
    UnknownDefinition(String),
    #[error("workflow `{0}` not found")]
    NotFound(String),
    #[error("workflow `{0}` already exists")]
    AlreadyExists(String),
    #[error("workflow `{0}` is not running")]
    NotRunning(String),
    #[error("activity `{0}` is not declared on the workflow")]
    UnknownActivity(String),
    #[error("activity `{0}` rejected: {1}")]
    ActivityRejected(String, String),
    #[error("{0}")]
    Message(String),
}
