//! Temporal reference adapter.
//!
//! Maps Forge workflow contracts onto Temporal-shaped client calls without
//! embedding a Temporal server or leaking Temporal SDK types into
//! `forge-contracts::workflow`.
//!
//! Production hosts must use [`FailClosedTemporalClient`] (or a real SDK client)
//! until an official Temporal SDK binding is wired. [`RecordingTemporalClient`]
//! exists only for conformance / unit tests.

mod run;

pub use run::{agent_run_memory_engine, agent_run_temporal_engine};

use forge_contracts::workflow::{
    ActivityInvocation, StartWorkflow, WorkflowDefinition, WorkflowEngine, WorkflowError,
    WorkflowFuture, WorkflowHandle, WorkflowSignal,
};
use forge_workflow::MemoryWorkflowEngine;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Temporal-shaped start request (adapter-local DTO).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TemporalStartWorkflow {
    pub namespace: String,
    pub task_queue: String,
    pub workflow_type: String,
    pub workflow_id: String,
    pub input: Value,
}

/// Temporal-shaped signal request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TemporalSignalWorkflow {
    pub namespace: String,
    pub workflow_id: String,
    pub signal_name: String,
    pub payload: Value,
}

/// Temporal-shaped activity schedule request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TemporalScheduleActivity {
    pub namespace: String,
    pub workflow_id: String,
    pub activity_type: String,
    pub attempt: u32,
    pub input: Value,
    pub idempotency_key: Option<String>,
}

/// Minimal client boundary used by the adapter (real Temporal SDK later).
pub trait TemporalClient: Send + Sync {
    fn start_workflow(&self, req: TemporalStartWorkflow) -> Result<String, WorkflowError>;
    fn signal_workflow(&self, req: TemporalSignalWorkflow) -> Result<(), WorkflowError>;
    fn cancel_workflow(&self, namespace: &str, workflow_id: &str) -> Result<(), WorkflowError>;
    fn schedule_activity(&self, req: TemporalScheduleActivity) -> Result<(), WorkflowError>;
}

fn unavailable(op: &str) -> WorkflowError {
    WorkflowError::Message(format!(
        "temporal client unavailable for `{op}`; configure a real SDK client or use FailClosedTemporalClient only until then"
    ))
}

/// Production default: refuse Temporal traffic until a real SDK client is wired.
///
/// Prefer this over [`RecordingTemporalClient`] in host wiring so accidental
/// "recording succeeds" cannot mask a missing Temporal backend.
#[derive(Debug, Default)]
pub struct FailClosedTemporalClient;

impl FailClosedTemporalClient {
    pub fn new() -> Self {
        Self
    }

    pub fn shared() -> Arc<Self> {
        Arc::new(Self::new())
    }
}

impl TemporalClient for FailClosedTemporalClient {
    fn start_workflow(&self, _req: TemporalStartWorkflow) -> Result<String, WorkflowError> {
        Err(unavailable("start_workflow"))
    }

    fn signal_workflow(&self, _req: TemporalSignalWorkflow) -> Result<(), WorkflowError> {
        Err(unavailable("signal_workflow"))
    }

    fn cancel_workflow(&self, _namespace: &str, _workflow_id: &str) -> Result<(), WorkflowError> {
        Err(unavailable("cancel_workflow"))
    }

    fn schedule_activity(&self, _req: TemporalScheduleActivity) -> Result<(), WorkflowError> {
        Err(unavailable("schedule_activity"))
    }
}

/// Records Temporal-shaped calls for conformance tests only — not for production hosts.
#[derive(Default)]
pub struct RecordingTemporalClient {
    pub starts: Mutex<Vec<TemporalStartWorkflow>>,
    pub signals: Mutex<Vec<TemporalSignalWorkflow>>,
    pub cancels: Mutex<Vec<(String, String)>>,
    pub activities: Mutex<Vec<TemporalScheduleActivity>>,
}

impl RecordingTemporalClient {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn shared() -> Arc<Self> {
        Arc::new(Self::new())
    }
}

impl TemporalClient for RecordingTemporalClient {
    fn start_workflow(&self, req: TemporalStartWorkflow) -> Result<String, WorkflowError> {
        let run_id = format!("temporal-run-{}", req.workflow_id);
        self.starts.lock().expect("poison").push(req);
        Ok(run_id)
    }

    fn signal_workflow(&self, req: TemporalSignalWorkflow) -> Result<(), WorkflowError> {
        self.signals.lock().expect("poison").push(req);
        Ok(())
    }

    fn cancel_workflow(&self, namespace: &str, workflow_id: &str) -> Result<(), WorkflowError> {
        self.cancels
            .lock()
            .expect("poison")
            .push((namespace.to_string(), workflow_id.to_string()));
        Ok(())
    }

    fn schedule_activity(&self, req: TemporalScheduleActivity) -> Result<(), WorkflowError> {
        self.activities.lock().expect("poison").push(req);
        Ok(())
    }
}

/// Forge [`WorkflowEngine`] that maps onto a [`TemporalClient`].
pub struct TemporalWorkflowEngine {
    namespace: String,
    client: Arc<dyn TemporalClient>,
    inner: MemoryWorkflowEngine,
    definitions: Mutex<HashMap<String, WorkflowDefinition>>,
}

impl TemporalWorkflowEngine {
    pub fn new(namespace: impl Into<String>, client: Arc<dyn TemporalClient>) -> Self {
        Self {
            namespace: namespace.into(),
            client,
            inner: MemoryWorkflowEngine::new(),
            definitions: Mutex::new(HashMap::new()),
        }
    }

    /// Production constructor: fail-closed Temporal client (no silent recording).
    pub fn production(namespace: impl Into<String>) -> Self {
        Self::new(namespace, FailClosedTemporalClient::shared())
    }

    pub fn namespace(&self) -> &str {
        &self.namespace
    }
}

impl WorkflowEngine for TemporalWorkflowEngine {
    fn register(&self, definition: WorkflowDefinition) -> Result<(), WorkflowError> {
        definition.validate()?;
        self.definitions
            .lock()
            .expect("poison")
            .insert(definition.id.clone(), definition.clone());
        self.inner.register(definition)
    }

    fn start<'a>(&'a self, request: StartWorkflow) -> WorkflowFuture<'a, WorkflowHandle> {
        Box::pin(async move {
            let def = self
                .definitions
                .lock()
                .expect("poison")
                .get(&request.definition_id)
                .cloned()
                .ok_or_else(|| WorkflowError::UnknownDefinition(request.definition_id.clone()))?;
            let mut handle = self.inner.start(request.clone()).await?;
            let run_id = self.client.start_workflow(TemporalStartWorkflow {
                namespace: self.namespace.clone(),
                task_queue: def.task_queue.clone(),
                workflow_type: def.id.clone(),
                workflow_id: request.workflow_id.clone(),
                input: request.input.clone(),
            })?;
            handle.run_id = run_id;
            Ok(handle)
        })
    }

    fn status<'a>(&'a self, workflow_id: &'a str) -> WorkflowFuture<'a, WorkflowHandle> {
        self.inner.status(workflow_id)
    }

    fn signal<'a>(
        &'a self,
        workflow_id: &'a str,
        signal: WorkflowSignal,
    ) -> WorkflowFuture<'a, WorkflowHandle> {
        Box::pin(async move {
            self.client.signal_workflow(TemporalSignalWorkflow {
                namespace: self.namespace.clone(),
                workflow_id: workflow_id.to_string(),
                signal_name: signal.name.clone(),
                payload: signal.payload.clone(),
            })?;
            self.inner.signal(workflow_id, signal).await
        })
    }

    fn cancel<'a>(&'a self, workflow_id: &'a str) -> WorkflowFuture<'a, WorkflowHandle> {
        Box::pin(async move {
            self.client.cancel_workflow(&self.namespace, workflow_id)?;
            self.inner.cancel(workflow_id).await
        })
    }

    fn complete<'a>(
        &'a self,
        workflow_id: &'a str,
        result: Value,
    ) -> WorkflowFuture<'a, WorkflowHandle> {
        self.inner.complete(workflow_id, result)
    }

    fn fail<'a>(
        &'a self,
        workflow_id: &'a str,
        error: String,
    ) -> WorkflowFuture<'a, WorkflowHandle> {
        self.inner.fail(workflow_id, error)
    }

    fn invoke_activity<'a>(
        &'a self,
        workflow_id: &'a str,
        invocation: ActivityInvocation,
    ) -> WorkflowFuture<'a, ActivityInvocation> {
        Box::pin(async move {
            let recorded = self.inner.invoke_activity(workflow_id, invocation).await?;
            self.client.schedule_activity(TemporalScheduleActivity {
                namespace: self.namespace.clone(),
                workflow_id: workflow_id.to_string(),
                activity_type: recorded.activity.clone(),
                attempt: recorded.attempt,
                input: recorded.input.clone(),
                idempotency_key: recorded.idempotency_key.clone(),
            })?;
            Ok(recorded)
        })
    }
}
