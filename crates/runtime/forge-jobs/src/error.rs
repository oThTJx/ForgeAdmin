use thiserror::Error;

pub type JobResult<T> = Result<T, JobError>;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum JobError {
    #[error("cancelled")]
    Cancelled,
    #[error("unknown job: {0}")]
    UnknownJob(String),
    #[error("job permission denied: {0}")]
    Denied(&'static str),
    #[error("lease lost")]
    LeaseLost,
    #[error("duplicate job handler registration: {0}")]
    DuplicateJob(String),
    #[error("job failed: {0}")]
    Failed(String),
    #[error("{0}")]
    Message(String),
}
