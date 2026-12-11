use crate::actor::JobActor;
use crate::error::JobError;
use crate::job::{JobDefinition, JobInvokeContext, JobPrincipal, JobRegistry};
use crate::queue::{Claim, ClaimedJob, JobEnvelope, JobOutcome, JobQueue};
use forge_kernel::context::{ExecutionContext, JobContext};
use forge_kernel::core::Cancellation;
use futures_util::future::FutureExt;
use serde_json::Value;
use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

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
    fn start(
        queue: Arc<dyn JobQueue>,
        claim: Claim,
        lost: Arc<AtomicBool>,
        cancel: Cancellation,
    ) -> Self {
        let lease = queue.lease_duration();
        if lease.is_zero() {
            return Self { handle: None };
        }
        let interval = (lease / 2).max(Duration::from_millis(1));
        let retry = (interval / 4).max(Duration::from_millis(1));
        let handle = tokio::spawn(async move {
            let mut deadline = Instant::now() + lease;
            let mut delay = interval;
            loop {
                tokio::time::sleep(delay).await;
                match queue.renew(&claim).await {
                    Ok(()) => {
                        deadline = Instant::now() + lease;
                        delay = interval;
                    }
                    Err(JobError::LeaseLost) => {
                        lost.store(true, Ordering::SeqCst);
                        cancel.cancel();
                        break;
                    }
                    Err(_) if Instant::now() >= deadline => {
                        lost.store(true, Ordering::SeqCst);
                        cancel.cancel();
                        break;
                    }
                    Err(_) => {
                        delay = retry;
                    }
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

    /// Share one cancellation token across several workers in the same process.
    pub fn with_cancellation(mut self, cancel: Cancellation) -> Self {
        self.cancel = cancel;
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
        let claimed = match self.queue.dequeue().await {
            Ok(v) => v?,
            Err(e) => {
                return Some(JobOutcome::Failed {
                    message: e.to_string(),
                })
            }
        };
        Some(self.execute(worker_principal, claimed).await)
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

    async fn execute(&self, worker_principal: &JobPrincipal, claimed: ClaimedJob) -> JobOutcome {
        let ClaimedJob {
            envelope,
            claim,
            deliveries,
        } = claimed;
        if self.cancel.is_cancelled() {
            let _ = self
                .queue
                .abandon(claim, true, "cancelled before execute")
                .await;
            return JobOutcome::Cancelled;
        }

        if let (Some(validator), Some(actor)) = (&self.actor_validator, &envelope.enqueued_by) {
            if let Err(e) = validator.validate(actor).await {
                let msg = e.to_string();
                let _ = self.queue.abandon(claim, false, &msg).await;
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
            let _ = self.queue.abandon(claim, false, decision.reason_code).await;
            return JobOutcome::Denied {
                reason: decision.reason_code,
            };
        }

        let Some(registered) = self.registry.get(&envelope.name) else {
            let msg = format!("unknown job: {}", envelope.name);
            let _ = self.queue.abandon(claim, false, &msg).await;
            return JobOutcome::Failed { message: msg };
        };

        if deliveries > registered.def.effective_max_deliveries() {
            let message = format!(
                "max deliveries exceeded: {deliveries} > {}",
                registered.def.effective_max_deliveries()
            );
            tracing::error!(
                job_id = %envelope.id,
                job = %envelope.name,
                schedule_id = %envelope.schedule_id.as_deref().unwrap_or_default(),
                attempt = envelope.attempt,
                deliveries,
                max_deliveries = registered.def.effective_max_deliveries(),
                "job max deliveries exceeded; dead-lettering"
            );
            return match self.queue.abandon(claim, false, &message).await {
                Ok(()) => JobOutcome::DeadLettered { message },
                Err(JobError::LeaseLost) => JobOutcome::LeaseLost,
                Err(other) => JobOutcome::Failed {
                    message: format!("{message}; abandon failed: {other}"),
                },
            };
        }

        let job_cancel = self.cancel.child();
        let lost = Arc::new(AtomicBool::new(false));
        let mut exec = ExecutionContext {
            cancellation: job_cancel.clone(),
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

        let job_id = envelope.id.clone();
        let job_name = envelope.name.clone();
        let schedule_id = envelope.schedule_id.clone().unwrap_or_default();
        let attempt = envelope.attempt;
        let started = Instant::now();
        let heartbeat = Heartbeat::start(
            self.queue.clone(),
            claim.clone(),
            lost.clone(),
            job_cancel.clone(),
        );
        // A handler panic must not unwind the worker task: contain it, record a
        // normal failure (retry/dead-letter policy still applies), keep polling.
        let invoke = AssertUnwindSafe(registered.handler.invoke(JobInvokeContext {
            job: &job_ctx,
            principal: actor,
            payload: envelope.payload.clone(),
        }))
        .catch_unwind();
        let invoke = async {
            tokio::select! {
                result = invoke => Some(result),
                _ = job_cancel.cancelled() => None,
            }
        };
        let invoke = match registered.def.timeout {
            Some(limit) => match tokio::time::timeout(limit, invoke).await {
                Ok(result) => result,
                Err(_) => {
                    drop(heartbeat);
                    if lost.load(Ordering::SeqCst) {
                        tracing::warn!(
                            job_id = %job_id,
                            job = %job_name,
                            schedule_id = %schedule_id,
                            attempt,
                            deliveries,
                            lease_lost = true,
                            "job lease lost during timeout"
                        );
                        return JobOutcome::LeaseLost;
                    }
                    let message = format!("handler timed out after {}ms", limit.as_millis());
                    tracing::error!(
                        job_id = %job_id,
                        job = %job_name,
                        schedule_id = %schedule_id,
                        attempt,
                        deliveries,
                        elapsed_ms = started.elapsed().as_millis() as u64,
                        error = %message,
                        "job timeout"
                    );
                    return self
                        .record_failure(claim, envelope, &registered.def, message)
                        .await;
                }
            },
            None => invoke.await,
        };
        drop(heartbeat);
        if lost.load(Ordering::SeqCst) {
            tracing::warn!(
                job_id = %job_id,
                job = %job_name,
                schedule_id = %schedule_id,
                attempt,
                deliveries,
                lease_lost = true,
                "job lease lost; discarding handler result"
            );
            return JobOutcome::LeaseLost;
        }
        let elapsed_ms = started.elapsed().as_millis() as u64;

        match invoke {
            Some(Ok(Ok(_))) => {
                tracing::debug!(
                    job_id = %job_id,
                    job = %job_name,
                    schedule_id = %schedule_id,
                    attempt,
                    deliveries,
                    elapsed_ms,
                    "job succeeded"
                );
                if let Err(e) = self.queue.complete(&claim).await {
                    tracing::error!(
                        job_id = %job_id,
                        job = %job_name,
                        attempt,
                        deliveries,
                        error = %e,
                        "job completion failed"
                    );
                    return match e {
                        JobError::LeaseLost => JobOutcome::LeaseLost,
                        other => JobOutcome::Failed {
                            message: format!("complete failed: {other}"),
                        },
                    };
                }
                JobOutcome::Succeeded
            }
            Some(Ok(Err(JobError::Cancelled))) => {
                tracing::warn!(
                    job_id = %job_id,
                    job = %job_name,
                    schedule_id = %schedule_id,
                    attempt,
                    deliveries,
                    elapsed_ms,
                    "job cancelled; requeueing"
                );
                let _ = self
                    .queue
                    .abandon(claim, true, "cancelled during execute")
                    .await;
                JobOutcome::Cancelled
            }
            Some(Ok(Err(e))) => {
                let message = e.to_string();
                tracing::warn!(
                    job_id = %job_id,
                    job = %job_name,
                    attempt,
                    deliveries,
                    elapsed_ms,
                    error = %message,
                    "job failed"
                );
                self.record_failure(claim, envelope, &registered.def, message)
                    .await
            }
            Some(Err(panic)) => {
                let message = format!("handler panic: {}", panic_message(panic.as_ref()));
                tracing::error!(
                    job_id = %job_id,
                    job = %job_name,
                    schedule_id = %schedule_id,
                    attempt,
                    deliveries,
                    elapsed_ms,
                    error = %message,
                    "job panicked; worker stays alive"
                );
                self.record_failure(claim, envelope, &registered.def, message)
                    .await
            }
            None => {
                let _ = self
                    .queue
                    .abandon(claim, true, "cancelled during execute")
                    .await;
                JobOutcome::Cancelled
            }
        }
    }

    /// Apply the definition's retry policy and abandon/requeue/dead-letter.
    async fn record_failure(
        &self,
        claim: Claim,
        envelope: JobEnvelope,
        def: &JobDefinition,
        message: String,
    ) -> JobOutcome {
        let retry = def.retryable && envelope.attempt < def.max_attempts;
        if let Err(qe) = self.queue.abandon(claim, retry, &message).await {
            return match qe {
                JobError::LeaseLost => JobOutcome::LeaseLost,
                other => JobOutcome::Failed {
                    message: format!("{message}; abandon failed: {other}"),
                },
            };
        }
        tracing::warn!(
            job_id = %envelope.id,
            job = %envelope.name,
            schedule_id = %envelope.schedule_id.as_deref().unwrap_or_default(),
            attempt = envelope.attempt,
            deliveries = envelope.deliveries,
            retry,
            error = %message,
            "job failure recorded"
        );
        JobOutcome::Failed { message }
    }
}

fn panic_message(panic: &(dyn std::any::Any + Send)) -> String {
    if let Some(value) = panic.downcast_ref::<&str>() {
        (*value).to_string()
    } else if let Some(value) = panic.downcast_ref::<String>() {
        value.clone()
    } else {
        "unknown panic".to_string()
    }
}
