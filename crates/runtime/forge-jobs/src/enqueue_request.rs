//! Outbox payload for transactional job enqueue (`job.enqueue_requested`).

use crate::actor::JobActor;
use crate::error::JobError;
use crate::queue::JobEnvelope;
use forge_contracts::capability::TenantScope;
use forge_contracts::events::EventEnvelope;
use forge_contracts::jobs::{EnqueueOptions, JobPriority};
use forge_contracts::obs::TraceContext;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const TOPIC_JOB_ENQUEUE_REQUESTED: &str = "job.enqueue_requested";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct JobEnqueueRequest {
    /// Tenant boundary for the queued job (ADR-031 §7). On emit it is stamped
    /// onto the `job.enqueue_requested` envelope; on parse the envelope's
    /// tenant is the authority (the payload copy is ignored).
    #[serde(default = "crate::queue::legacy_tenant_scope")]
    pub tenant: TenantScope,
    pub name: String,
    pub payload: Value,
    /// Required. Active-key uniqueness (pending|running) makes relay retries safe.
    pub unique_key: String,
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub available_at_ms: Option<u64>,
    #[serde(default)]
    pub actor: Option<JobActor>,
    #[serde(default)]
    pub trace_context: Option<TraceContext>,
    #[serde(default)]
    pub schedule_id: Option<String>,
    #[serde(default)]
    pub enqueue_id: Option<String>,
}

impl JobEnqueueRequest {
    pub fn into_enqueue(self) -> (JobEnvelope, EnqueueOptions) {
        let mut envelope = JobEnvelope::new(self.tenant, self.name, self.payload);
        if let Some(actor) = self.actor {
            envelope = envelope.with_actor(actor);
        }
        if let Some(trace) = self.trace_context {
            envelope = envelope.with_trace(trace);
        }
        envelope.schedule_id = self.schedule_id;
        envelope.enqueue_id = self.enqueue_id.clone();
        envelope.unique_key = Some(self.unique_key.clone());
        envelope.priority = self.priority;
        let options = EnqueueOptions {
            priority: JobPriority(self.priority),
            available_at_ms: self.available_at_ms,
            unique_key: Some(self.unique_key),
            enqueue_id: self.enqueue_id,
        };
        (envelope, options)
    }
}

pub fn enqueue_requested_event(request: JobEnqueueRequest) -> Result<EventEnvelope, JobError> {
    let name = request.name.trim();
    if name.is_empty() {
        return Err(JobError::Message(
            "job.enqueue_requested requires name".into(),
        ));
    }
    let unique_key = request.unique_key.trim();
    if unique_key.is_empty() {
        return Err(JobError::Message(
            "job.enqueue_requested requires unique_key".into(),
        ));
    }
    let normalized = JobEnqueueRequest {
        name: name.to_string(),
        unique_key: unique_key.to_string(),
        ..request
    };
    let tenant = normalized.tenant.clone();
    let payload =
        serde_json::to_value(&normalized).map_err(|e| JobError::Message(e.to_string()))?;
    Ok(EventEnvelope::new(tenant, TOPIC_JOB_ENQUEUE_REQUESTED, payload).version(1))
}

pub fn parse_enqueue_request(event: &EventEnvelope) -> Result<JobEnqueueRequest, JobError> {
    if event.name != TOPIC_JOB_ENQUEUE_REQUESTED {
        return Err(JobError::Message(format!(
            "expected topic {TOPIC_JOB_ENQUEUE_REQUESTED}, got {}",
            event.name
        )));
    }
    let request: JobEnqueueRequest = serde_json::from_value(event.payload.clone())
        .map_err(|e| JobError::Message(format!("invalid job.enqueue_requested payload: {e}")))?;
    let name = request.name.trim();
    if name.is_empty() {
        return Err(JobError::Message(
            "job.enqueue_requested requires name".into(),
        ));
    }
    let unique_key = request.unique_key.trim();
    if unique_key.is_empty() {
        return Err(JobError::Message(
            "job.enqueue_requested requires unique_key".into(),
        ));
    }
    Ok(JobEnqueueRequest {
        name: name.to_string(),
        unique_key: unique_key.to_string(),
        // The event envelope is the only tenant authority (ADR-031 §7); never
        // trust a payload-supplied tenant that disagrees with it.
        tenant: event.tenant.clone(),
        ..request
    })
}
