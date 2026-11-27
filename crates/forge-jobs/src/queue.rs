use crate::actor::JobActor;
use crate::error::{JobError, JobResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::VecDeque;
use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Mutex;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobEnvelope {
    pub id: String,
    pub name: String,
    pub payload: Value,
    pub attempt: u32,
    /// Who enqueued this job — execute-time authz uses this, not the worker process.
    #[serde(default)]
    pub enqueued_by: Option<JobActor>,
}

impl JobEnvelope {
    pub fn new(name: impl Into<String>, payload: Value) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            name: name.into(),
            payload,
            attempt: 1,
            enqueued_by: None,
        }
    }

    pub fn with_actor(mut self, actor: JobActor) -> Self {
        self.enqueued_by = Some(actor);
        self
    }

    pub fn next_attempt(&self) -> Self {
        Self {
            id: self.id.clone(),
            name: self.name.clone(),
            payload: self.payload.clone(),
            attempt: self.attempt.saturating_add(1),
            enqueued_by: self.enqueued_by.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobOutcome {
    Succeeded,
    Failed { message: String },
    Cancelled,
    Denied { reason: &'static str },
}

pub type JobQueueFuture<'a, T> = Pin<Box<dyn Future<Output = JobResult<T>> + Send + 'a>>;

/// Exponential backoff seconds for attempt `n` (1-based), capped at 64s.
pub fn retry_backoff_secs(attempt: u32) -> u64 {
    let exp = attempt.saturating_sub(1).min(6);
    1u64 << exp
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
/// - Memory/File: `dequeue` removes the row; `complete` is a no-op; `abandon(retry)` re-enqueues.
/// - Postgres: `dequeue` leases the row; `complete` deletes; `abandon` unlocks / dead-letters.
#[allow(clippy::len_without_is_empty)] // `len` is async; sync `is_empty` would be misleading
pub trait JobQueue: Send + Sync {
    fn enqueue(&self, envelope: JobEnvelope) -> JobQueueFuture<'_, ()>;
    fn dequeue(&self) -> JobQueueFuture<'_, Option<JobEnvelope>>;
    fn len(&self) -> JobQueueFuture<'_, usize>;

    /// Acknowledge successful processing of a claimed job.
    fn complete<'a>(&'a self, _id: &'a str) -> JobQueueFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    /// After failure / deny / cancel: unlock or dead-letter.
    /// When `retry` is true, `envelope` should already be the next attempt.
    fn abandon<'a>(
        &'a self,
        envelope: JobEnvelope,
        retry: bool,
        _error: &'a str,
    ) -> JobQueueFuture<'a, ()> {
        Box::pin(async move {
            if retry {
                self.enqueue(envelope).await?;
            }
            Ok(())
        })
    }
}

/// In-memory FIFO queue.
#[derive(Default)]
pub struct MemoryJobQueue {
    inner: Mutex<VecDeque<JobEnvelope>>,
}

impl MemoryJobQueue {
    pub fn new() -> Self {
        Self::default()
    }
}

impl JobQueue for MemoryJobQueue {
    fn enqueue(&self, envelope: JobEnvelope) -> JobQueueFuture<'_, ()> {
        Box::pin(async move {
            self.inner.lock().expect("queue").push_back(envelope);
            Ok(())
        })
    }

    fn dequeue(&self) -> JobQueueFuture<'_, Option<JobEnvelope>> {
        Box::pin(async move { Ok(self.inner.lock().expect("queue").pop_front()) })
    }

    fn len(&self) -> JobQueueFuture<'_, usize> {
        Box::pin(async move { Ok(self.inner.lock().expect("queue").len()) })
    }
}

/// JSON-file durable queue (survives process restart; single-process lock).
pub struct FileJobQueue {
    path: PathBuf,
    inner: Mutex<VecDeque<JobEnvelope>>,
}

impl FileJobQueue {
    pub fn open(path: impl AsRef<Path>) -> JobResult<Self> {
        let path = path.as_ref().to_path_buf();
        let queue = if path.exists() {
            let raw = fs::read_to_string(&path)
                .map_err(|e| JobError::Message(format!("read queue: {e}")))?;
            if raw.trim().is_empty() {
                VecDeque::new()
            } else {
                let items: Vec<JobEnvelope> = serde_json::from_str(&raw)
                    .map_err(|e| JobError::Message(format!("parse queue: {e}")))?;
                items.into()
            }
        } else {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|e| JobError::Message(format!("mkdir: {e}")))?;
            }
            VecDeque::new()
        };
        Ok(Self {
            path,
            inner: Mutex::new(queue),
        })
    }

    fn persist(&self, guard: &VecDeque<JobEnvelope>) -> JobResult<()> {
        let items: Vec<&JobEnvelope> = guard.iter().collect();
        let raw = serde_json::to_string_pretty(&items)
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
            let mut guard = self.inner.lock().expect("queue");
            guard.push_back(envelope);
            self.persist(&guard)
        })
    }

    fn dequeue(&self) -> JobQueueFuture<'_, Option<JobEnvelope>> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("queue");
            let item = guard.pop_front();
            self.persist(&guard)?;
            Ok(item)
        })
    }

    fn len(&self) -> JobQueueFuture<'_, usize> {
        Box::pin(async move { Ok(self.inner.lock().expect("queue").len()) })
    }
}
