//! Layered execution contexts — data, not DI scopes (ADR-003).

use forge_core::{Cancellation, Identity};
use std::time::Instant;
use uuid::Uuid;

#[derive(Clone, Debug)]
pub struct ExecutionId(pub String);

impl ExecutionId {
    pub fn new() -> Self {
        Self(Uuid::new_v4().to_string())
    }
}

impl Default for ExecutionId {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Debug)]
pub struct TraceId(pub String);

impl TraceId {
    pub fn new() -> Self {
        Self(Uuid::new_v4().to_string())
    }
}

impl Default for TraceId {
    fn default() -> Self {
        Self::new()
    }
}

/// Shared across HTTP / Job / Agent run.
#[derive(Clone, Debug)]
pub struct ExecutionContext {
    pub execution_id: ExecutionId,
    pub trace_id: TraceId,
    pub deadline: Option<Instant>,
    pub cancellation: Cancellation,
}

impl ExecutionContext {
    pub fn new() -> Self {
        Self {
            execution_id: ExecutionId::new(),
            trace_id: TraceId::new(),
            deadline: None,
            cancellation: Cancellation::new(),
        }
    }

    pub fn child(&self) -> Self {
        Self {
            execution_id: ExecutionId::new(),
            trace_id: self.trace_id.clone(),
            deadline: self.deadline,
            cancellation: self.cancellation.child(),
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancellation.is_cancelled()
    }
}

impl Default for ExecutionContext {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Debug)]
pub struct RequestContext {
    pub execution: ExecutionContext,
    pub request_id: String,
    pub identity: Option<Identity>,
}

impl RequestContext {
    pub fn new(identity: Option<Identity>) -> Self {
        let execution = ExecutionContext::new();
        Self {
            request_id: execution.execution_id.0.clone(),
            execution,
            identity,
        }
    }
}

#[derive(Clone, Debug)]
pub struct JobContext {
    pub execution: ExecutionContext,
    pub job_id: String,
    pub attempt: u32,
}

#[derive(Clone, Debug)]
pub struct AgentRunContext {
    pub execution: ExecutionContext,
    pub run_id: String,
    pub thread_id: Option<String>,
}
