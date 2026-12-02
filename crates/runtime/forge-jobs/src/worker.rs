use crate::actor::JobActor;
use crate::error::JobError;
use crate::job::{JobInvokeContext, JobPrincipal, JobRegistry};
use crate::queue::{JobEnvelope, JobOutcome, JobQueue};
use forge_kernel::context::{ExecutionContext, JobContext};
use forge_kernel::core::Cancellation;
use serde_json::Value;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

/// Optional live check against the enqueuer snapshot (e.g. perm_version / disabled user).
pub trait JobActorValidator: Send + Sync {
    fn validate<'a>(
        &'a self,
        actor: &'a JobActor,
    ) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send + 'a>>;
}

/// Closure-based [`JobActorValidator`] for apps that already have a user directory.
pub struct FnJobActorValidator<F> {
    check: F,
}

impl<F> FnJobActorValidator<F> {
    pub fn new(check: F) -> Self {
        Self { check }
    }
}

impl<F, Fut> JobActorValidator for FnJobActorValidator<F>
where
    F: Fn(&JobActor) -> Fut + Send + Sync,
    Fut: Future<Output = Result<(), JobError>> + Send + 'static,
{
    fn validate<'a>(
        &'a self,
        actor: &'a JobActor,
    ) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send + 'a>> {
        Box::pin((self.check)(actor))
    }
}

pub struct JobWorker {
    registry: JobRegistry,
    queue: Arc<dyn JobQueue>,
    cancel: Cancellation,
    actor_validator: Option<Arc<dyn JobActorValidator>>,
}

/// Aborts the lease heartbeat on drop (including panic/cancel unwinds).
struct Heartbeat {
    handle: Option<tokio::task::JoinHandle<()>>,
}

impl Heartbeat {
    fn start(queue: Arc<dyn JobQueue>, id: String) -> Self {
        let lease = queue.lease_duration();
        if lease.is_zero() {
            return Self { handle: None };
        }
        let interval = (lease / 2).max(Duration::from_millis(1));
        let handle = tokio::spawn(async move {
            loop {
                tokio::time::sleep(interval).await;
                if queue.renew(&id).await.is_err() {
                    break;
                }
            }
        });
        Self {
            handle: Some(handle),
        }
    }
}

impl Drop for Heartbeat {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            handle.abort();
        }
    }
}

impl JobWorker {
    pub fn new(registry: JobRegistry, queue: Arc<dyn JobQueue>) -> Self {
        Self {
            registry,
            queue,
            cancel: Cancellation::new(),
            actor_validator: None,
        }
    }

    pub fn with_actor_validator(mut self, validator: Arc<dyn JobActorValidator>) -> Self {
        self.actor_validator = Some(validator);
        self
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
        self.enqueue_traced(principal, name, payload, None).await
    }

    /// Enqueue with an optional W3C [`forge_contracts::obs::TraceContext`] from the caller
    /// (e.g. HTTP request). When omitted, the worker still accepts envelopes that
    /// already carry `trace_context` from other producers.
    pub async fn enqueue_traced(
        &self,
        principal: &JobPrincipal,
        name: impl Into<String>,
        payload: Value,
        trace: Option<forge_contracts::obs::TraceContext>,
    ) -> Result<JobEnvelope, JobError> {
        let name = name.into();
        let decision = self.registry.can_enqueue(principal, &name);
        if !decision.allowed() {
            return Err(JobError::Denied(decision.reason_code));
        }
        let mut envelope =
            JobEnvelope::new(name, payload).with_actor(JobActor::from_principal(principal));
        if let Some(trace) = trace {
            envelope = envelope.with_trace(trace);
        }
        self.queue.enqueue(envelope.clone()).await?;
        Ok(envelope)
    }

    /// Process one queued job (if any). Returns `None` when the queue is empty.
    ///
    /// `worker_principal` is only a fallback when an envelope has no `enqueued_by`
    /// (anonymous / pre-actor queue items).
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

    /// Drain immediately-available jobs.
    ///
    /// Jobs waiting on retry backoff or an unexpired lease remain in the queue
    /// for [`Self::run_loop`], which polls after the idle delay.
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

    /// Poll forever until cancelled, discarding outcomes (long-lived worker).
    ///
    /// Prefer this over [`Self::run_loop`] in a server: `run_loop` retains every
    /// outcome and would grow without bound.
    pub async fn run_forever(&self, principal: &JobPrincipal, idle: Duration) {
        loop {
            if self.cancel.is_cancelled() {
                break;
            }
            match self.run_once(principal).await {
                Some(outcome) => {
                    if matches!(outcome, JobOutcome::Cancelled) || self.cancel.is_cancelled() {
                        break;
                    }
                }
                None => tokio::time::sleep(idle).await,
            }
        }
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
            let _ = self
                .queue
                .abandon(envelope, true, "cancelled before execute")
                .await;
            return JobOutcome::Cancelled;
        }

        if let (Some(validator), Some(actor)) = (&self.actor_validator, &envelope.enqueued_by) {
            if let Err(e) = validator.validate(actor).await {
                let msg = e.to_string();
                let _ = self.queue.abandon(envelope, false, &msg).await;
                return JobOutcome::Denied {
                    reason: "actor_stale",
                };
            }
        }

        // Prefer the enqueuer's permission snapshot so worker identity cannot escalate.
        let actor_owned = envelope
            .enqueued_by
            .clone()
            .map(JobActor::into_principal)
            .unwrap_or_else(|| worker_principal.clone());
        let actor = &actor_owned;

        let decision = self.registry.can_enqueue(actor, &envelope.name);
        if !decision.allowed() {
            let _ = self
                .queue
                .abandon(envelope, false, decision.reason_code)
                .await;
            return JobOutcome::Denied {
                reason: decision.reason_code,
            };
        }

        let Some(registered) = self.registry.get(&envelope.name) else {
            let msg = format!("unknown job: {}", envelope.name);
            let _ = self.queue.abandon(envelope, false, &msg).await;
            return JobOutcome::Failed { message: msg };
        };

        let mut exec = ExecutionContext {
            cancellation: self.cancel.child(),
            ..ExecutionContext::new()
        };
        // Restore W3C trace id from the envelope so worker spans join the
        // HTTP → queue → worker chain (Plan 05 Task 4).
        if let Some(trace) = &envelope.trace_context {
            exec.trace_id = forge_kernel::context::TraceId(trace.trace_id.clone());
        }
        let job_ctx = JobContext {
            execution: exec,
            job_id: envelope.id.clone(),
            attempt: envelope.attempt,
        };

        let heartbeat = Heartbeat::start(self.queue.clone(), envelope.id.clone());
        let invoke = registered
            .handler
            .invoke(JobInvokeContext {
                job: &job_ctx,
                principal: actor,
                payload: envelope.payload.clone(),
            })
            .await;
        drop(heartbeat);

        match invoke {
            Ok(_) => {
                if let Err(e) = self.queue.complete(&envelope.id).await {
                    return JobOutcome::Failed {
                        message: format!("complete failed: {e}"),
                    };
                }
                JobOutcome::Succeeded
            }
            Err(JobError::Cancelled) => {
                let _ = self
                    .queue
                    .abandon(envelope, true, "cancelled during execute")
                    .await;
                JobOutcome::Cancelled
            }
            Err(e) => {
                let message = e.to_string();
                let def = &registered.def;
                let retry = def.retryable && envelope.attempt < def.max_attempts;
                let next = if retry {
                    envelope.next_attempt()
                } else {
                    envelope
                };
                if let Err(qe) = self.queue.abandon(next, retry, &message).await {
                    return JobOutcome::Failed {
                        message: format!("{message}; abandon failed: {qe}"),
                    };
                }
                JobOutcome::Failed { message }
            }
        }
    }
}
