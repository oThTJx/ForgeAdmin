use crate::actor::JobActor;
use crate::error::{JobError, JobResult};
use forge_contracts::capability::TenantScope;
use forge_contracts::jobs::{EnqueueOptions, EnqueueResult, JobPriority};
use forge_contracts::obs::TraceContext;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobEnvelope {
    pub id: String,
    /// Tenant boundary of this job (ADR-031 §7). Business modules must pass
    /// `Tenant`; only platform jobs may use `Global`. Never read from payload.
    /// Missing on deserialize fails closed (no legacy default).
    pub tenant: TenantScope,
    /// TenantProduct instance binding captured at enqueue time.
    #[serde(default)]
    pub tenant_product_id: Option<String>,
    pub name: String,
    pub payload: Value,
    pub attempt: u32,
    /// Number of successful claims (deliveries), including crashes. Reset on enqueue.
    #[serde(default)]
    pub deliveries: u32,
    /// Schedule that produced this job, if any.
    #[serde(default)]
    pub schedule_id: Option<String>,
    /// Who enqueued this job — execute-time authz uses this, not the worker process.
    #[serde(default)]
    pub enqueued_by: Option<JobActor>,
    #[serde(default)]
    pub priority: i32,
    /// When set, at most one matching pending job may exist. Enforced by both
    /// `enqueue` and `enqueue_with` (options may override the value).
    #[serde(default)]
    pub unique_key: Option<String>,
    #[serde(default)]
    pub enqueue_id: Option<String>,
    /// W3C trace context captured at enqueue time.
    #[serde(default)]
    pub trace_context: Option<TraceContext>,
}

impl JobEnvelope {
    pub fn new(tenant: TenantScope, name: impl Into<String>, payload: Value) -> Self {
        let tenant_product_id = match &tenant {
            TenantScope::Tenant(id) => forge_kernel::core::current_tenant_product()
                .filter(|scope| &scope.tenant_id == id)
                .map(|scope| scope.tenant_product_id),
            TenantScope::Global => None,
        };
        Self {
            id: Uuid::new_v4().to_string(),
            tenant,
            tenant_product_id,
            name: name.into(),
            payload,
            attempt: 1,
            deliveries: 0,
            schedule_id: None,
            enqueued_by: None,
            priority: JobPriority::default().0,
            unique_key: None,
            enqueue_id: None,
            trace_context: None,
        }
    }

    pub fn with_tenant_product_id(mut self, tenant_product_id: impl Into<String>) -> Self {
        self.tenant_product_id = Some(tenant_product_id.into());
        self
    }

    pub fn with_actor(mut self, actor: JobActor) -> Self {
        self.enqueued_by = Some(actor);
        self
    }

    pub fn with_trace(mut self, trace: TraceContext) -> Self {
        self.trace_context = Some(trace);
        self
    }

    pub fn apply_options(mut self, options: &EnqueueOptions) -> Self {
        // Merge, don't clobber: producers may set `unique_key` / `priority`
        // directly on the envelope (payment, outbox) and then call `enqueue`.
        // `EnqueueOptions::default()` must not erase those fields.
        if options.priority != JobPriority::default() {
            self.priority = options.priority.0;
        }
        if options.unique_key.is_some() {
            self.unique_key = options.unique_key.clone();
        }
        if options.enqueue_id.is_some() {
            self.enqueue_id = options.enqueue_id.clone();
        }
        self
    }

    pub fn next_attempt(&self) -> Self {
        Self {
            id: self.id.clone(),
            tenant: self.tenant.clone(),
            tenant_product_id: self.tenant_product_id.clone(),
            name: self.name.clone(),
            payload: self.payload.clone(),
            attempt: self.attempt.saturating_add(1),
            deliveries: self.deliveries,
            schedule_id: self.schedule_id.clone(),
            enqueued_by: self.enqueued_by.clone(),
            priority: self.priority,
            unique_key: self.unique_key.clone(),
            enqueue_id: self.enqueue_id.clone(),
            trace_context: self.trace_context.clone(),
        }
    }
}

/// Options derived from fields already present on an envelope, so plain
/// `enqueue` keeps its dedupe / priority / correlation semantics across
/// adapters instead of silently resetting them.
pub(crate) fn options_from_envelope(envelope: &JobEnvelope) -> EnqueueOptions {
    EnqueueOptions {
        priority: JobPriority(envelope.priority),
        unique_key: envelope.unique_key.clone(),
        enqueue_id: envelope.enqueue_id.clone(),
        ..EnqueueOptions::default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobOutcome {
    Succeeded,
    Failed { message: String },
    DeadLettered { message: String },
    Cancelled,
    LeaseLost,
    Denied { reason: &'static str },
}

/// Identity of one successful claim. Every mutation of that claim is fenced by
/// the lease token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    pub job_id: String,
    pub lease_token: String,
}

/// One claim plus the envelope and its cumulative delivery count.
#[derive(Debug, Clone)]
pub struct ClaimedJob {
    pub envelope: JobEnvelope,
    pub claim: Claim,
    pub deliveries: u32,
}

pub type JobQueueFuture<'a, T> = Pin<Box<dyn Future<Output = JobResult<T>> + Send + 'a>>;

/// Exponential backoff seconds for attempt `n` (1-based), capped at 64s.
pub fn retry_backoff_secs(attempt: u32) -> u64 {
    let exp = attempt.saturating_sub(1).min(6);
    1u64 << exp
}

/// Persisted job state: pending/available-at plus the current lease deadline.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct QueuedJob {
    envelope: JobEnvelope,
    available_at_ms: u64,
    locked_until_ms: Option<u64>,
    #[serde(default)]
    lease_token: Option<String>,
    #[serde(default)]
    created_at_ms: u64,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn backoff_delay(unit: Duration, attempt: u32) -> Duration {
    let millis = unit
        .as_millis()
        .saturating_mul(u128::from(retry_backoff_secs(attempt)));
    Duration::from_millis(millis.min(u128::from(u64::MAX)) as u64)
}

fn job_is_claimable(job: &QueuedJob, now: u64) -> bool {
    job.available_at_ms <= now
        && job
            .locked_until_ms
            .map(|until| until <= now)
            .unwrap_or(true)
}

fn job_is_running(job: &QueuedJob, now: u64) -> bool {
    job.locked_until_ms
        .map(|until| until > now)
        .unwrap_or(false)
}

/// Claim the highest-priority available job (`priority DESC`, then `available_at`, `created_at`).
fn claim_ready(queue: &mut [QueuedJob], lease: Duration) -> Option<ClaimedJob> {
    let now = now_ms();
    let lease_ms = lease.as_millis().min(u128::from(u64::MAX)) as u64;
    let idx = queue
        .iter()
        .enumerate()
        .filter(|(_, job)| job_is_claimable(job, now))
        .min_by(|(_, a), (_, b)| {
            b.envelope
                .priority
                .cmp(&a.envelope.priority)
                .then_with(|| a.available_at_ms.cmp(&b.available_at_ms))
                .then_with(|| a.created_at_ms.cmp(&b.created_at_ms))
        })
        .map(|(i, _)| i)?;
    let job = &mut queue[idx];
    job.locked_until_ms = Some(now.saturating_add(lease_ms));
    let lease_token = Uuid::new_v4().to_string();
    job.lease_token = Some(lease_token.clone());
    job.envelope.deliveries = job.envelope.deliveries.saturating_add(1);
    Some(ClaimedJob {
        envelope: job.envelope.clone(),
        claim: Claim {
            job_id: job.envelope.id.clone(),
            lease_token,
        },
        deliveries: job.envelope.deliveries,
    })
}

fn find_unique_conflict<'a>(queue: &'a [QueuedJob], unique_key: &str) -> Option<&'a QueuedJob> {
    queue
        .iter()
        .find(|job| job.envelope.unique_key.as_deref() == Some(unique_key))
}

fn find_claim_mut<'a>(queue: &'a mut [QueuedJob], claim: &Claim) -> Option<&'a mut QueuedJob> {
    queue.iter_mut().find(|job| {
        job.envelope.id == claim.job_id
            && job.lease_token.as_deref() == Some(claim.lease_token.as_str())
    })
}

fn push_queued(queue: &mut Vec<QueuedJob>, envelope: JobEnvelope, available_at_ms: u64) {
    let created = now_ms();
    queue.push(QueuedJob {
        envelope,
        available_at_ms,
        locked_until_ms: None,
        lease_token: None,
        created_at_ms: created,
    });
}

#[cfg(test)]
mod backoff_tests {
    use super::retry_backoff_secs;

    #[test]
    fn backoff_grows_then_caps() {
        assert_eq!(retry_backoff_secs(1), 1);
        assert_eq!(retry_backoff_secs(2), 2);
        assert_eq!(retry_backoff_secs(3), 4);
        assert_eq!(retry_backoff_secs(7), 64);
        assert_eq!(retry_backoff_secs(99), 64);
    }
}

/// Pluggable job queue (ADR-017 / ADR-018). Async so Postgres adapters fit cleanly.
///
/// Claim semantics:
/// - Memory/File: lease + exponential backoff + dead-letter. File persists
///   pending and leased state, so a restart reclaims after the lease expires.
///   The worker heartbeats `renew` for long handlers.
/// - Postgres: SQL lease (`FOR UPDATE SKIP LOCKED`) + backoff + dead-letter,
///   with `locked_by` ownership checks; use it for multi-process workers.
#[allow(clippy::len_without_is_empty)] // `len` is async; sync `is_empty` would be misleading
pub trait JobQueue: Send + Sync {
    fn enqueue(&self, envelope: JobEnvelope) -> JobQueueFuture<'_, ()>;
    fn dequeue(&self) -> JobQueueFuture<'_, Option<ClaimedJob>>;
    fn len(&self) -> JobQueueFuture<'_, usize>;

    /// Enqueue with priority / delay / unique-key options.
    ///
    /// Default applies options then calls [`JobQueue::enqueue`] (no uniqueness).
    fn enqueue_with(
        &self,
        envelope: JobEnvelope,
        options: EnqueueOptions,
    ) -> JobQueueFuture<'_, EnqueueResult> {
        Box::pin(async move {
            let envelope = envelope.apply_options(&options);
            let job_id = envelope.id.clone();
            self.enqueue(envelope).await?;
            Ok(EnqueueResult::Enqueued { job_id })
        })
    }

    /// Lease length for a claimed job. `ZERO` disables heartbeats.
    fn lease_duration(&self) -> Duration {
        Duration::ZERO
    }

    /// Extend the lease of an in-flight job (heartbeat).
    fn renew<'a>(&'a self, _claim: &'a Claim) -> JobQueueFuture<'a, ()> {
        Box::pin(async { Err(JobError::LeaseLost) })
    }

    /// Acknowledge successful processing of a claimed job.
    fn complete<'a>(&'a self, _claim: &'a Claim) -> JobQueueFuture<'a, ()> {
        Box::pin(async { Err(JobError::LeaseLost) })
    }

    /// After failure / deny / cancel: unlock or dead-letter. The queue owns the
    /// attempt increment.
    fn abandon<'a>(
        &'a self,
        _claim: Claim,
        _retry: bool,
        _error: &'a str,
    ) -> JobQueueFuture<'a, ()> {
        Box::pin(async { Err(JobError::LeaseLost) })
    }

    /// Durable dead-letter records (newest first). Default: none.
    fn dead_letters(&self) -> JobQueueFuture<'_, Vec<DeadLetter>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    /// Remove a dead-letter row by job id. Default: unsupported.
    fn discard_dead_letter<'a>(&'a self, _id: &'a str) -> JobQueueFuture<'a, ()> {
        Box::pin(async { Err(JobError::Denied("dead_letter_discard_unsupported")) })
    }

    /// Move a dead-letter back onto the queue (attempt reset to 0). Default: unsupported.
    fn requeue_dead_letter<'a>(&'a self, _id: &'a str) -> JobQueueFuture<'a, JobEnvelope> {
        Box::pin(async { Err(JobError::Denied("dead_letter_requeue_unsupported")) })
    }

    /// Backlog counts for admin observability. Default: empty.
    fn stats(&self) -> JobQueueFuture<'_, JobQueueStats> {
        Box::pin(async { Ok(JobQueueStats::default()) })
    }

    /// Age in seconds of the oldest due pending job (`available_at <= now`).
    /// Returns `0.0` when the queue has no due pending work.
    fn oldest_pending_age_secs(&self) -> JobQueueFuture<'_, f64> {
        Box::pin(async { Ok(0.0) })
    }

    /// Drop dead-letter rows older than `older_than_secs` (retention). Default: unsupported.
    fn purge_dead_letters(&self, _older_than_secs: u64) -> JobQueueFuture<'_, u64> {
        Box::pin(async { Err(JobError::Denied("dead_letter_purge_unsupported")) })
    }
}

/// Durable record of a job that exhausted retries (or failed terminally).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeadLetter {
    pub envelope: JobEnvelope,
    pub error: String,
}

/// Queue backlog observability (pending / leased / delayed / dead-letter).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct JobQueueStats {
    pub pending: u64,
    pub running: u64,
    pub retrying: u64,
    pub failed: u64,
}

/// In-memory FIFO queue with lease + backoff.
pub struct MemoryJobQueue {
    inner: Mutex<Vec<QueuedJob>>,
    dead: Mutex<Vec<(JobEnvelope, String)>>,
    lease: Duration,
    backoff_unit: Duration,
}

impl Default for MemoryJobQueue {
    fn default() -> Self {
        Self {
            inner: Mutex::new(Vec::new()),
            dead: Mutex::new(Vec::new()),
            lease: Duration::from_secs(30),
            backoff_unit: Duration::from_secs(1),
        }
    }
}

impl MemoryJobQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_lease(mut self, lease: Duration) -> Self {
        self.lease = lease;
        self
    }

    pub fn with_backoff_unit(mut self, unit: Duration) -> Self {
        self.backoff_unit = unit;
        self
    }

    pub fn dead_letters(&self) -> Vec<(JobEnvelope, String)> {
        self.dead.lock().expect("dead").clone()
    }
}

impl JobQueue for MemoryJobQueue {
    fn enqueue(&self, envelope: JobEnvelope) -> JobQueueFuture<'_, ()> {
        Box::pin(async move {
            let options = options_from_envelope(&envelope);
            self.enqueue_with(envelope, options).await.map(|_| ())
        })
    }

    fn enqueue_with(
        &self,
        envelope: JobEnvelope,
        options: EnqueueOptions,
    ) -> JobQueueFuture<'_, EnqueueResult> {
        Box::pin(async move {
            let mut envelope = envelope.apply_options(&options);
            envelope.deliveries = 0;
            let available_at_ms = options.available_at_ms.unwrap_or_else(now_ms);
            let mut guard = self.inner.lock().expect("queue");
            if let Some(key) = envelope.unique_key.as_deref() {
                if let Some(existing) = find_unique_conflict(&guard, key) {
                    return Ok(EnqueueResult::AlreadyPending {
                        job_id: existing.envelope.id.clone(),
                    });
                }
            }
            if let Some(existing) = guard.iter().find(|job| job.envelope.id == envelope.id) {
                return Ok(EnqueueResult::AlreadyPending {
                    job_id: existing.envelope.id.clone(),
                });
            }
            let job_id = envelope.id.clone();
            push_queued(&mut guard, envelope, available_at_ms);
            Ok(EnqueueResult::Enqueued { job_id })
        })
    }

    fn dequeue(&self) -> JobQueueFuture<'_, Option<ClaimedJob>> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("queue");
            Ok(claim_ready(&mut guard, self.lease))
        })
    }

    fn len(&self) -> JobQueueFuture<'_, usize> {
        Box::pin(async move { Ok(self.inner.lock().expect("queue").len()) })
    }

    fn lease_duration(&self) -> Duration {
        self.lease
    }

    fn renew<'a>(&'a self, claim: &'a Claim) -> JobQueueFuture<'a, ()> {
        Box::pin(async move {
            let now = now_ms();
            let until = now.saturating_add(self.lease.as_millis().min(u128::from(u64::MAX)) as u64);
            let mut guard = self.inner.lock().expect("queue");
            let Some(job) = find_claim_mut(&mut guard, claim) else {
                return Err(JobError::LeaseLost);
            };
            if !job
                .locked_until_ms
                .map(|value| value > now)
                .unwrap_or(false)
            {
                return Err(JobError::LeaseLost);
            }
            job.locked_until_ms = Some(until);
            Ok(())
        })
    }

    fn complete<'a>(&'a self, claim: &'a Claim) -> JobQueueFuture<'a, ()> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("queue");
            let Some(idx) = guard.iter().position(|job| {
                job.envelope.id == claim.job_id
                    && job.lease_token.as_deref() == Some(claim.lease_token.as_str())
            }) else {
                return Err(JobError::LeaseLost);
            };
            guard.remove(idx);
            Ok(())
        })
    }

    fn abandon<'a>(&'a self, claim: Claim, retry: bool, error: &'a str) -> JobQueueFuture<'a, ()> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("queue");
            let Some(idx) = guard.iter().position(|job| {
                job.envelope.id == claim.job_id
                    && job.lease_token.as_deref() == Some(claim.lease_token.as_str())
            }) else {
                return Err(JobError::LeaseLost);
            };
            if retry {
                let next = guard[idx].envelope.next_attempt();
                let delay = backoff_delay(self.backoff_unit, next.attempt);
                let available_at_ms =
                    now_ms().saturating_add(delay.as_millis().min(u128::from(u64::MAX)) as u64);
                let job = &mut guard[idx];
                job.envelope = next;
                job.available_at_ms = available_at_ms;
                job.locked_until_ms = None;
                job.lease_token = None;
            } else {
                let job = guard.remove(idx);
                self.dead
                    .lock()
                    .expect("dead")
                    .push((job.envelope, error.to_string()));
            }
            Ok(())
        })
    }

    fn dead_letters(&self) -> JobQueueFuture<'_, Vec<DeadLetter>> {
        Box::pin(async move {
            let dead = self.dead.lock().expect("dead").clone();
            Ok(dead
                .into_iter()
                .map(|(envelope, error)| DeadLetter { envelope, error })
                .collect())
        })
    }

    fn stats(&self) -> JobQueueFuture<'_, JobQueueStats> {
        Box::pin(async move {
            let now = now_ms();
            let queue = self.inner.lock().expect("queue");
            let mut pending = 0u64;
            let mut running = 0u64;
            let mut retrying = 0u64;
            for job in queue.iter() {
                if job_is_running(job, now) {
                    running += 1;
                } else if job.available_at_ms > now {
                    retrying += 1;
                } else {
                    pending += 1;
                }
            }
            let failed = self.dead.lock().expect("dead").len() as u64;
            Ok(JobQueueStats {
                pending,
                running,
                retrying,
                failed,
            })
        })
    }

    fn oldest_pending_age_secs(&self) -> JobQueueFuture<'_, f64> {
        Box::pin(async move {
            let now = now_ms();
            let queue = self.inner.lock().expect("queue");
            let oldest = queue
                .iter()
                .filter(|job| !job_is_running(job, now) && job.available_at_ms <= now)
                .map(|job| job.available_at_ms)
                .min();
            Ok(oldest
                .map(|at| (now.saturating_sub(at) as f64) / 1000.0)
                .unwrap_or(0.0))
        })
    }

    fn purge_dead_letters(&self, _older_than_secs: u64) -> JobQueueFuture<'_, u64> {
        // Memory dead letters lack timestamps; purge clears all when retention is requested.
        Box::pin(async move {
            let mut dead = self.dead.lock().expect("dead");
            let n = dead.len() as u64;
            dead.clear();
            Ok(n)
        })
    }

    fn discard_dead_letter<'a>(&'a self, id: &'a str) -> JobQueueFuture<'a, ()> {
        Box::pin(async move {
            let mut dead = self.dead.lock().expect("dead");
            let before = dead.len();
            dead.retain(|(env, _)| env.id != id);
            if dead.len() == before {
                return Err(JobError::Message(format!("dead letter not found: {id}")));
            }
            Ok(())
        })
    }

    fn requeue_dead_letter<'a>(&'a self, id: &'a str) -> JobQueueFuture<'a, JobEnvelope> {
        Box::pin(async move {
            let mut envelope = self
                .dead
                .lock()
                .expect("dead")
                .iter()
                .find(|(env, _)| env.id == id)
                .map(|(env, _)| env.clone())
                .ok_or_else(|| JobError::Message(format!("dead letter not found: {id}")))?;
            if self
                .inner
                .lock()
                .expect("poison")
                .iter()
                .any(|job| job.envelope.id == id)
            {
                return Err(JobError::Message(format!("job is already active: {id}")));
            }
            envelope.attempt = 0;
            envelope.deliveries = 0;
            match self
                .enqueue_with(envelope.clone(), EnqueueOptions::new())
                .await?
            {
                EnqueueResult::Enqueued { .. } => {
                    self.dead
                        .lock()
                        .expect("dead")
                        .retain(|(env, _)| env.id != id);
                }
                EnqueueResult::AlreadyPending { .. } => {
                    return Err(JobError::Message(format!("job is already active: {id}")));
                }
            }
            Ok(envelope)
        })
    }
}

/// JSON-file durable queue for a single worker process.
///
/// Pending and leased state are persisted with an atomic rename; a crash leaves
/// the lease in place and it is reclaimed after expiry. Multi-process workers
/// should use `PgJobQueue`.
pub struct FileJobQueue {
    path: PathBuf,
    dead_path: PathBuf,
    inner: Mutex<Vec<QueuedJob>>,
    lease: Duration,
    backoff_unit: Duration,
}

impl FileJobQueue {
    pub fn open(path: impl AsRef<Path>) -> JobResult<Self> {
        let path = path.as_ref().to_path_buf();
        let dead_path = path.with_extension("dead.jsonl");
        let queue: Vec<QueuedJob> = if path.exists() {
            let raw = fs::read_to_string(&path)
                .map_err(|e| JobError::Message(format!("read queue: {e}")))?;
            if raw.trim().is_empty() {
                Vec::new()
            } else {
                serde_json::from_str(&raw)
                    .map_err(|e| JobError::Message(format!("parse queue: {e}")))?
            }
        } else {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|e| JobError::Message(format!("mkdir: {e}")))?;
            }
            Vec::new()
        };
        Ok(Self {
            path,
            dead_path,
            inner: Mutex::new(queue),
            lease: Duration::from_secs(30),
            backoff_unit: Duration::from_secs(1),
        })
    }

    pub fn with_lease(mut self, lease: Duration) -> Self {
        self.lease = lease;
        self
    }

    pub fn with_backoff_unit(mut self, unit: Duration) -> Self {
        self.backoff_unit = unit;
        self
    }

    pub fn dead_path(&self) -> &Path {
        &self.dead_path
    }

    fn rewrite_dead_letters(&self, letters: &[DeadLetter]) -> JobResult<()> {
        if let Some(parent) = self.dead_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| JobError::Message(format!("mkdir dead letters: {e}")))?;
        }
        let mut body = String::new();
        for letter in letters {
            let line = serde_json::to_string(letter)
                .map_err(|e| JobError::Message(format!("serialize dead letter: {e}")))?;
            body.push_str(&line);
            body.push('\n');
        }
        let tmp = self.dead_path.with_extension("dead.tmp");
        fs::write(&tmp, body).map_err(|e| JobError::Message(format!("write dead letters: {e}")))?;
        fs::rename(&tmp, &self.dead_path)
            .map_err(|e| JobError::Message(format!("rename dead letters: {e}")))?;
        Ok(())
    }

    pub fn dead_letters(&self) -> JobResult<Vec<DeadLetter>> {
        if !self.dead_path.exists() {
            return Ok(Vec::new());
        }
        let raw = fs::read_to_string(&self.dead_path)
            .map_err(|e| JobError::Message(format!("read dead letters: {e}")))?;
        raw.lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| {
                serde_json::from_str::<DeadLetter>(line)
                    .map_err(|e| JobError::Message(format!("parse dead letter: {e}")))
            })
            .collect()
    }

    fn persist(&self, guard: &[QueuedJob]) -> JobResult<()> {
        let raw = serde_json::to_string_pretty(guard)
            .map_err(|e| JobError::Message(format!("serialize queue: {e}")))?;
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, raw).map_err(|e| JobError::Message(format!("write tmp: {e}")))?;
        fs::rename(&tmp, &self.path)
            .map_err(|e| JobError::Message(format!("rename queue: {e}")))?;
        Ok(())
    }
}

impl JobQueue for FileJobQueue {
    fn enqueue(&self, envelope: JobEnvelope) -> JobQueueFuture<'_, ()> {
        Box::pin(async move {
            let options = options_from_envelope(&envelope);
            self.enqueue_with(envelope, options).await.map(|_| ())
        })
    }

    fn enqueue_with(
        &self,
        envelope: JobEnvelope,
        options: EnqueueOptions,
    ) -> JobQueueFuture<'_, EnqueueResult> {
        Box::pin(async move {
            let mut envelope = envelope.apply_options(&options);
            envelope.deliveries = 0;
            let available_at_ms = options.available_at_ms.unwrap_or_else(now_ms);
            let mut guard = self.inner.lock().expect("queue");
            if let Some(key) = envelope.unique_key.as_deref() {
                if let Some(existing) = find_unique_conflict(&guard, key) {
                    return Ok(EnqueueResult::AlreadyPending {
                        job_id: existing.envelope.id.clone(),
                    });
                }
            }
            if let Some(existing) = guard.iter().find(|job| job.envelope.id == envelope.id) {
                return Ok(EnqueueResult::AlreadyPending {
                    job_id: existing.envelope.id.clone(),
                });
            }
            let job_id = envelope.id.clone();
            push_queued(&mut guard, envelope, available_at_ms);
            self.persist(&guard)?;
            Ok(EnqueueResult::Enqueued { job_id })
        })
    }

    fn dequeue(&self) -> JobQueueFuture<'_, Option<ClaimedJob>> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("queue");
            let item = claim_ready(&mut guard, self.lease);
            self.persist(&guard)?;
            Ok(item)
        })
    }

    fn len(&self) -> JobQueueFuture<'_, usize> {
        Box::pin(async move { Ok(self.inner.lock().expect("queue").len()) })
    }

    fn lease_duration(&self) -> Duration {
        self.lease
    }

    fn renew<'a>(&'a self, claim: &'a Claim) -> JobQueueFuture<'a, ()> {
        Box::pin(async move {
            let now = now_ms();
            let until = now.saturating_add(self.lease.as_millis().min(u128::from(u64::MAX)) as u64);
            let mut guard = self.inner.lock().expect("queue");
            let Some(job) = find_claim_mut(&mut guard, claim) else {
                return Err(JobError::LeaseLost);
            };
            if !job
                .locked_until_ms
                .map(|value| value > now)
                .unwrap_or(false)
            {
                return Err(JobError::LeaseLost);
            }
            job.locked_until_ms = Some(until);
            self.persist(&guard)?;
            Ok(())
        })
    }

    fn complete<'a>(&'a self, claim: &'a Claim) -> JobQueueFuture<'a, ()> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("queue");
            let Some(idx) = guard.iter().position(|job| {
                job.envelope.id == claim.job_id
                    && job.lease_token.as_deref() == Some(claim.lease_token.as_str())
            }) else {
                return Err(JobError::LeaseLost);
            };
            guard.remove(idx);
            self.persist(&guard)
        })
    }

    fn abandon<'a>(&'a self, claim: Claim, retry: bool, error: &'a str) -> JobQueueFuture<'a, ()> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("queue");
            let Some(idx) = guard.iter().position(|job| {
                job.envelope.id == claim.job_id
                    && job.lease_token.as_deref() == Some(claim.lease_token.as_str())
            }) else {
                return Err(JobError::LeaseLost);
            };
            if retry {
                let next = guard[idx].envelope.next_attempt();
                let delay = backoff_delay(self.backoff_unit, next.attempt);
                let available_at_ms =
                    now_ms().saturating_add(delay.as_millis().min(u128::from(u64::MAX)) as u64);
                let job = &mut guard[idx];
                job.envelope = next;
                job.available_at_ms = available_at_ms;
                job.locked_until_ms = None;
                job.lease_token = None;
                return self.persist(&guard);
            }

            let job = guard.remove(idx);
            self.persist(&guard)?;
            drop(guard);

            use std::io::Write;
            if let Some(parent) = self.dead_path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| JobError::Message(format!("mkdir dead letters: {e}")))?;
            }
            let record = DeadLetter {
                envelope: job.envelope,
                error: error.to_string(),
            };
            let line = serde_json::to_string(&record)
                .map_err(|e| JobError::Message(format!("serialize dead letter: {e}")))?;
            let mut file = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.dead_path)
                .map_err(|e| JobError::Message(format!("open dead letters: {e}")))?;
            writeln!(file, "{line}")
                .map_err(|e| JobError::Message(format!("write dead letter: {e}")))?;
            Ok(())
        })
    }

    fn dead_letters(&self) -> JobQueueFuture<'_, Vec<DeadLetter>> {
        let result = FileJobQueue::dead_letters(self);
        Box::pin(async move { result })
    }

    fn discard_dead_letter<'a>(&'a self, id: &'a str) -> JobQueueFuture<'a, ()> {
        Box::pin(async move {
            let mut letters = FileJobQueue::dead_letters(self)?;
            let before = letters.len();
            letters.retain(|d| d.envelope.id != id);
            if letters.len() == before {
                return Err(JobError::Message(format!("dead letter not found: {id}")));
            }
            self.rewrite_dead_letters(&letters)
        })
    }

    fn requeue_dead_letter<'a>(&'a self, id: &'a str) -> JobQueueFuture<'a, JobEnvelope> {
        Box::pin(async move {
            let mut letters = FileJobQueue::dead_letters(self)?;
            let mut envelope = letters
                .iter()
                .find(|d| d.envelope.id == id)
                .map(|d| d.envelope.clone())
                .ok_or_else(|| JobError::Message(format!("dead letter not found: {id}")))?;
            if self
                .inner
                .lock()
                .expect("poison")
                .iter()
                .any(|job| job.envelope.id == id)
            {
                return Err(JobError::Message(format!("job is already active: {id}")));
            }
            envelope.attempt = 0;
            envelope.deliveries = 0;
            match self
                .enqueue_with(envelope.clone(), EnqueueOptions::new())
                .await?
            {
                EnqueueResult::Enqueued { .. } => {
                    letters.retain(|d| d.envelope.id != id);
                    self.rewrite_dead_letters(&letters)?;
                }
                EnqueueResult::AlreadyPending { .. } => {
                    return Err(JobError::Message(format!("job is already active: {id}")));
                }
            }
            Ok(envelope)
        })
    }
}
