use crate::actor::JobActor;
use crate::error::JobError;
use crate::job::{JobInvokeContext, JobPrincipal, JobRegistry};
use crate::queue::{JobEnvelope, JobOutcome, JobQueue};
use forge_context::{ExecutionContext, JobContext};
use forge_core::{AuthorizationDecision, Cancellation};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

pub struct JobWorker {
    registry: JobRegistry,
    queue: Arc<dyn JobQueue>,
    cancel: Cancellation,
}

impl JobWorker {
    pub fn new(registry: JobRegistry, queue: Arc<dyn JobQueue>) -> Self {
        Self {
            registry,
            queue,
            cancel: Cancellation::new(),
        }
    }

    pub fn cancellation(&self) -> &Cancellation {
        &self.cancel
    }

    pub async fn enqueue(
        &self,
        principal: &JobPrincipal,
        name: impl Into<String>,
        payload: Value,
    ) -> Result<JobEnvelope, JobError> {
        let name = name.into();
        match self.registry.can_enqueue(principal, &name) {
            AuthorizationDecision::Allow => {}
            AuthorizationDecision::Deny { reason_code } => {
                return Err(JobError::Denied(reason_code));
            }
        }
        let envelope =
            JobEnvelope::new(name, payload).with_actor(JobActor::from_principal(principal));
        self.queue.enqueue(envelope.clone()).await?;
        Ok(envelope)
    }

    /// Process one queued job (if any). Returns `None` when the queue is empty.
    ///
    /// `worker_principal` is only a fallback when an envelope has no `enqueued_by`
    /// (legacy / anonymous queue items).
    pub async fn run_once(&self, worker_principal: &JobPrincipal) -> Option<JobOutcome> {
        if self.cancel.is_cancelled() {
            return Some(JobOutcome::Cancelled);
        }
        let envelope = match self.queue.dequeue().await {
            Ok(v) => v?,
            Err(e) => {
                return Some(JobOutcome::Failed {
                    message: e.to_string(),
                })
            }
        };
        Some(self.execute(worker_principal, envelope).await)
    }

    /// Drain until empty or cancelled.
    pub async fn drain(&self, principal: &JobPrincipal) -> Vec<JobOutcome> {
        let mut out = Vec::new();
        while let Some(outcome) = self.run_once(principal).await {
            out.push(outcome);
            if self.cancel.is_cancelled() {
                break;
            }
        }
        out
    }

    /// Poll the queue until cancelled (ADR-019). Sleeps `idle` when empty.
    pub async fn run_loop(&self, principal: &JobPrincipal, idle: Duration) -> Vec<JobOutcome> {
        let mut out = Vec::new();
        loop {
            if self.cancel.is_cancelled() {
                break;
            }
            match self.run_once(principal).await {
                Some(outcome) => {
                    let stop =
                        matches!(outcome, JobOutcome::Cancelled) || self.cancel.is_cancelled();
                    out.push(outcome);
                    if stop {
                        break;
                    }
                }
                None => {
                    tokio::time::sleep(idle).await;
                }
            }
        }
        out
    }

    async fn execute(&self, worker_principal: &JobPrincipal, envelope: JobEnvelope) -> JobOutcome {
        if self.cancel.is_cancelled() {
            return JobOutcome::Cancelled;
        }

        // Prefer the enqueuer's permission snapshot so worker identity cannot escalate.
        let actor_owned = envelope
            .enqueued_by
            .clone()
            .map(JobActor::into_principal)
            .unwrap_or_else(|| worker_principal.clone());
        let actor = &actor_owned;

        match self.registry.can_enqueue(actor, &envelope.name) {
            AuthorizationDecision::Allow => {}
            AuthorizationDecision::Deny { reason_code } => {
                return JobOutcome::Denied {
                    reason: reason_code,
                };
            }
        }

        let Some(registered) = self.registry.get(&envelope.name) else {
            return JobOutcome::Failed {
                message: format!("unknown job: {}", envelope.name),
            };
        };

        let exec = ExecutionContext {
            cancellation: self.cancel.child(),
            ..ExecutionContext::new()
        };
        let job_ctx = JobContext {
            execution: exec,
            job_id: envelope.id.clone(),
            attempt: envelope.attempt,
        };

        let invoke = registered
            .handler
            .invoke(JobInvokeContext {
                job: &job_ctx,
                principal: actor,
                payload: envelope.payload.clone(),
            })
            .await;

        match invoke {
            Ok(_) => JobOutcome::Succeeded,
            Err(JobError::Cancelled) => JobOutcome::Cancelled,
            Err(e) => {
                let message = e.to_string();
                let def = &registered.def;
                if def.retryable && envelope.attempt < def.max_attempts {
                    let _ = self.queue.enqueue(envelope.next_attempt()).await;
                }
                JobOutcome::Failed { message }
            }
        }
    }
}
