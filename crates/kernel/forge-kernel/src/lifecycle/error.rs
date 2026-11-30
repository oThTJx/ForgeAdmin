use thiserror::Error;

#[derive(Debug, Error)]
pub enum LifecycleError {
    #[error("invalid state transition: {from:?}   {to:?}")]
    InvalidTransition {
        from: super::state::ApplicationState,
        to: super::state::ApplicationState,
    },

    #[error("resource shutdown failed: {name}: {message}")]
    ResourceShutdown { name: String, message: String },

    #[error("shutdown already completed with errors")]
    ShutdownFailed,

    #[error("{0}")]
    Message(String),
}

pub type LifecycleResult<T> = Result<T, LifecycleError>;
