//! Durable per-delivery job run history (Plan B operability).

use crate::{JobError, JobResult};
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;

pub type JobRunFuture<'a, T> = Pin<Box<dyn Future<Output = JobResult<T>> + Send + 'a>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobRunStatus {
    Running,
    Succeeded,
    Failed,
    Cancelled,
    Dead,
    LeaseLost,
}

impl JobRunStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Dead => "dead",
            Self::LeaseLost => "lease_lost",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "running" => Some(Self::Running),
            "succeeded" => Some(Self::Succeeded),
            "failed" => Some(Self::Failed),
            "cancelled" => Some(Self::Cancelled),
            "dead" => Some(Self::Dead),
            "lease_lost" => Some(Self::LeaseLost),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JobRun {
    pub id: String,
    pub job_id: String,
    pub name: String,
    pub attempt: u32,
    pub delivery: u32,
    pub worker_id: String,
    pub status: JobRunStatus,
    pub scheduled_for: Option<u64>,
    pub started_at: u64,
    pub finished_at: Option<u64>,
    pub duration_ms: Option<u64>,
    pub error: Option<String>,
    pub trace_id: Option<String>,
    pub schedule_id: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct JobRunListQuery {
    pub status: Option<JobRunStatus>,
    pub name: Option<String>,
    pub job_id: Option<String>,
    pub limit: usize,
    pub offset: usize,
}

impl JobRunListQuery {
    pub fn clamped(mut self) -> Self {
        if self.limit == 0 {
            self.limit = 50;
        }
        self.limit = self.limit.min(200);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobRunList {
    pub total: u64,
    pub items: Vec<JobRun>,
}

pub fn run_id(job_id: &str, delivery: u32) -> String {
    format!("{job_id}:{delivery}")
}

pub trait JobRunStore: Send + Sync {
    fn start(&self, run: JobRun) -> JobRunFuture<'_, ()>;
    fn finish(
        &self,
        id: &str,
        status: JobRunStatus,
        finished_at: u64,
        duration_ms: u64,
        error: Option<String>,
    ) -> JobRunFuture<'_, ()>;
    fn get(&self, id: String) -> JobRunFuture<'_, Option<JobRun>>;
    fn list(&self, query: JobRunListQuery) -> JobRunFuture<'_, JobRunList>;
    fn purge_finished(&self, older_than_unix: u64) -> JobRunFuture<'_, u64>;
}

#[derive(Default)]
pub struct MemoryJobRunStore {
    inner: Mutex<Vec<JobRun>>,
}

impl MemoryJobRunStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl JobRunStore for MemoryJobRunStore {
    fn start(&self, run: JobRun) -> JobRunFuture<'_, ()> {
        Box::pin(async move {
            let mut guard = self
                .inner
                .lock()
                .map_err(|_| JobError::Message("poison".into()))?;
            if let Some(idx) = guard.iter().position(|r| r.id == run.id) {
                guard[idx] = run;
            } else {
                guard.push(run);
            }
            Ok(())
        })
    }

    fn finish(
        &self,
        id: &str,
        status: JobRunStatus,
        finished_at: u64,
        duration_ms: u64,
        error: Option<String>,
    ) -> JobRunFuture<'_, ()> {
        let id = id.to_string();
        Box::pin(async move {
            let mut guard = self
                .inner
                .lock()
                .map_err(|_| JobError::Message("poison".into()))?;
            if let Some(row) = guard.iter_mut().find(|r| r.id == id) {
                row.status = status;
                row.finished_at = Some(finished_at);
                row.duration_ms = Some(duration_ms);
                row.error = error;
            } else {
                tracing::warn!(
                    run_id = %id,
                    status = status.as_str(),
                    "job run finish updated 0 rows (missing start?)"
                );
            }
            Ok(())
        })
    }

    fn get(&self, id: String) -> JobRunFuture<'_, Option<JobRun>> {
        Box::pin(async move {
            let guard = self
                .inner
                .lock()
                .map_err(|_| JobError::Message("poison".into()))?;
            Ok(guard.iter().find(|r| r.id == id).cloned())
        })
    }

    fn list(&self, query: JobRunListQuery) -> JobRunFuture<'_, JobRunList> {
        Box::pin(async move {
            let query = query.clamped();
            let guard = self
                .inner
                .lock()
                .map_err(|_| JobError::Message("poison".into()))?;
            let mut items: Vec<JobRun> = guard
                .iter()
                .filter(|r| {
                    query.status.is_none_or(|s| r.status == s)
                        && query.name.as_ref().is_none_or(|n| &r.name == n)
                        && query.job_id.as_ref().is_none_or(|j| &r.job_id == j)
                })
                .cloned()
                .collect();
            items.sort_by(|a, b| b.started_at.cmp(&a.started_at).then(b.id.cmp(&a.id)));
            let total = items.len() as u64;
            let items = items
                .into_iter()
                .skip(query.offset)
                .take(query.limit)
                .collect();
            Ok(JobRunList { total, items })
        })
    }

    fn purge_finished(&self, older_than_unix: u64) -> JobRunFuture<'_, u64> {
        Box::pin(async move {
            let mut guard = self
                .inner
                .lock()
                .map_err(|_| JobError::Message("poison".into()))?;
            let before = guard.len();
            guard.retain(|r| {
                r.status == JobRunStatus::Running
                    || r.finished_at
                        .is_none_or(|finished| finished >= older_than_unix)
            });
            Ok((before - guard.len()) as u64)
        })
    }
}
