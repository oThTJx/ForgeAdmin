use crate::actor::JobActor;
use crate::error::JobError;
use crate::job::{JobDefinition, JobInvokeContext, JobPrincipal, JobRegistry};
use crate::queue::{Claim, ClaimedJob, JobEnvelope, JobOutcome, JobQueue};
use crate::run::{run_id, JobRun, JobRunStatus, JobRunStore};
use forge_contracts::capability::TenantScope;
use forge_kernel::context::{ExecutionContext, JobContext};
use forge_kernel::core::{
    identity_tenant, with_tenant, with_tenant_product, Cancellation, TenantContext,
    TenantProductScope,
};
use futures_util::future::FutureExt;
use serde_json::Value;
use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Optional live check against the enqueuer snapshot (e.g. perm_version / disabled user).
fn scope_product(envelope: &JobEnvelope) -> Option<TenantProductScope> {
    match (&envelope.tenant, &envelope.tenant_product_id) {
        (TenantScope::Tenant(id), Some(product_id)) => Some(TenantProductScope {
            tenant_id: id.clone(),
            tenant_product_id: product_id.clone(),
        }),
        _ => None,
    }
}

async fn in_product_scope<F: Future>(scope: Option<TenantProductScope>, fut: F) -> F::Output {
    match scope {
        Some(scope) => with_tenant_product(scope, fut).await,
        None => fut.await,
    }
}

fn scope_context(scope: &TenantScope) -> TenantContext {
    match scope {
        TenantScope::Tenant(id) => TenantContext::Tenant(id.clone()),
        TenantScope::Global => TenantContext::Global,
    }
}

/// Optional live check against the enqueuer snapshot (e.g. perm_version / disabled user).
pub trait JobActorValidator: Send + Sync {
    fn validate<'a>(
        &'a self,
        actor: &'a JobActor,
    ) -> Pin<Box<dyn Future<Output = Result<(), JobError>> + Send + 'a>>;
}

/// Host-side delivery observer (metrics / tracing). Kept out of Prometheus crates.
pub trait JobDeliveryObserver: Send + Sync {
    fn on_started(&self, job_name: &str);
    fn on_finished(&self, job_name: &str, outcome: &JobOutcome, duration: Duration);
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
    run_store: Option<Arc<dyn JobRunStore>>,
    observer: Option<Arc<dyn JobDeliveryObserver>>,
    worker_id: String,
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
            // Spawned tasks do not inherit the worker's task-local scope; lease
            // renewal is a cross-tenant queue operation.
            forge_kernel::core::with_tenant(
                forge_kernel::core::TenantContext::Global,
                async move {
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
                },
            )
            .await;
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
            run_store: None,
            observer: None,
            worker_id: "unknown".into(),
        }
    }

    pub fn with_actor_validator(mut self, validator: Arc<dyn JobActorValidator>) -> Self {
        self.actor_validator = Some(validator);
        self
    }

    /// Persist a per-delivery run history row (Plan B). Store errors are logged
    /// and never change queue outcomes.
    pub fn with_run_store(mut self, store: Arc<dyn JobRunStore>, worker_id: String) -> Self {
        self.run_store = Some(store);
        self.worker_id = if worker_id.is_empty() {
            "unknown".into()
        } else {
            worker_id
        };
        self
    }

    /// Observe started/finished deliveries without coupling to a metrics backend.
    pub fn with_observer(mut self, observer: Arc<dyn JobDeliveryObserver>) -> Self {
        self.observer = Some(observer);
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
        // Tenant comes from the trusted enqueuer identity, never from payload.
        // A missing claim is an explicit platform `Global` (ADR-031 §7).
        let tenant = TenantScope::from_raw(identity_tenant(&principal.identity))
            .map_err(|error| JobError::Message(format!("invalid tenant: {error}")))?;
        let mut envelope =
            JobEnvelope::new(tenant, name, payload).with_actor(JobActor::from_principal(principal));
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
        // Claiming and settling a job are platform queue operations that touch
        // every tenant; the handler itself re-enters its own tenant scope below.
        let claimed = match forge_kernel::core::with_tenant(
            forge_kernel::core::TenantContext::Global,
            self.queue.dequeue(),
        )
        .await
        {
            Ok(v) => v?,
            Err(e) => {
                return Some(JobOutcome::Failed {
                    message: e.to_string(),
                })
            }
        };
        Some(
            forge_kernel::core::with_tenant(
                forge_kernel::core::TenantContext::Global,
                self.execute(worker_principal, claimed),
            )
            .await,
        )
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
        let started = Instant::now();
        if let Some(observer) = &self.observer {
            observer.on_started(&envelope.name);
        }
        // Run history carries the job's tenant so RLS can scope run listings.
        let tenant_context = scope_context(&envelope.tenant);
        let product_scope = scope_product(&envelope);
        let outcome = with_tenant(tenant_context.clone(), async {
            in_product_scope(
                product_scope.clone(),
                self.record_start(&envelope, deliveries),
            )
            .await;
            in_product_scope(
                product_scope,
                self.execute_claimed(worker_principal, envelope.clone(), claim, deliveries),
            )
            .await
        })
        .await;
        let duration = started.elapsed();
        if let Some(observer) = &self.observer {
            observer.on_finished(&envelope.name, &outcome, duration);
        }
        with_tenant(
            tenant_context,
            self.record_finish(&envelope, deliveries, &outcome, started),
        )
        .await;
        outcome
    }

    async fn record_start(&self, envelope: &JobEnvelope, deliveries: u32) {
        let Some(store) = &self.run_store else {
            return;
        };
        let now = unix_now();
        let run = JobRun {
            id: run_id(&envelope.id, deliveries),
            job_id: envelope.id.clone(),
            name: envelope.name.clone(),
            attempt: envelope.attempt,
            delivery: deliveries,
            worker_id: self.worker_id.clone(),
            status: JobRunStatus::Running,
            scheduled_for: None,
            started_at: now,
            finished_at: None,
            duration_ms: None,
            error: None,
            trace_id: envelope.trace_context.as_ref().map(|t| t.trace_id.clone()),
            schedule_id: envelope.schedule_id.clone(),
        };
        if let Err(err) = store.start(run).await {
            tracing::warn!(
                job_id = %envelope.id,
                deliveries,
                error = %err,
                "job run start failed; continuing delivery"
            );
        }
    }

    async fn record_finish(
        &self,
        envelope: &JobEnvelope,
        deliveries: u32,
        outcome: &JobOutcome,
        started: Instant,
    ) {
        let Some(store) = &self.run_store else {
            return;
        };
        let (status, error) = match outcome {
            JobOutcome::Succeeded => (JobRunStatus::Succeeded, None),
            JobOutcome::Failed { message } => (JobRunStatus::Failed, Some(message.clone())),
            JobOutcome::DeadLettered { message } => (JobRunStatus::Dead, Some(message.clone())),
            JobOutcome::Cancelled => (JobRunStatus::Cancelled, None),
            JobOutcome::LeaseLost => (JobRunStatus::LeaseLost, None),
            JobOutcome::Denied { reason } => {
                (JobRunStatus::Failed, Some(format!("denied:{reason}")))
            }
        };
        let finished_at = unix_now();
        let duration_ms = started.elapsed().as_millis() as u64;
        let id = run_id(&envelope.id, deliveries);
        if let Err(err) = store
            .finish(&id, status, finished_at, duration_ms, error)
            .await
        {
            tracing::warn!(
                job_id = %envelope.id,
                deliveries,
                error = %err,
                "job run finish failed; queue outcome unchanged"
            );
        }
    }

    async fn execute_claimed(
        &self,
        worker_principal: &JobPrincipal,
        envelope: JobEnvelope,
        claim: Claim,
        deliveries: u32,
    ) -> JobOutcome {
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
            return match self.queue.abandon(claim, false, &msg).await {
                Ok(()) => JobOutcome::DeadLettered { message: msg },
                Err(JobError::LeaseLost) => JobOutcome::LeaseLost,
                Err(other) => JobOutcome::Failed {
                    message: format!("{msg}; abandon failed: {other}"),
                },
            };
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
        let tenant_context = scope_context(&envelope.tenant);
        let product_scope = scope_product(&envelope);
        let invoke = with_tenant(tenant_context, async {
            in_product_scope(
                product_scope,
                AssertUnwindSafe(registered.handler.invoke(JobInvokeContext {
                    job: &job_ctx,
                    principal: actor,
                    payload: envelope.payload.clone(),
                    tenant: envelope.tenant.clone(),
                    tenant_product_id: envelope.tenant_product_id.clone(),
                }))
                .catch_unwind(),
            )
            .await
        });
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
                        .record_failure(claim, envelope, &registered.def, deliveries, message)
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
                self.record_failure(claim, envelope, &registered.def, deliveries, message)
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
                self.record_failure(claim, envelope, &registered.def, deliveries, message)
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
        deliveries: u32,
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
            deliveries,
            retry,
            error = %message,
            "job failure recorded"
        );
        if retry {
            JobOutcome::Failed { message }
        } else {
            JobOutcome::DeadLettered { message }
        }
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

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
