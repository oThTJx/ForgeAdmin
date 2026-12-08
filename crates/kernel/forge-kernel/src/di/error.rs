use super::key::ServiceKey;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DiError {
    #[error("service already registered: {0}")]
    DuplicateRegistration(ServiceKey),

    #[error("service not registered: {0}")]
    NotRegistered(ServiceKey),

    #[error("container is shut down; resolution rejected")]
    ShutDown,

    #[error("type restore failed for {0}")]
    TypeRestore(ServiceKey),
}

pub type DiResult<T> = Result<T, DiError>;
