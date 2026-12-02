use thiserror::Error;

pub type EventResult<T> = Result<T, EventError>;

#[derive(Debug, Error)]
pub enum EventError {
    #[error("{0}")]
    Message(String),
    #[error("{0}")]
    Data(#[from] forge_data::DataError),
    #[error("publish failed: {0}")]
    Publish(String),
}
