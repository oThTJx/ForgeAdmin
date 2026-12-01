//! Stable data-layer errors.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum DataError {
    #[error("not found")]
    NotFound,

    #[error("constraint: {0}")]
    Constraint(String),

    #[error("transaction: {0}")]
    Transaction(String),

    #[error("decode: {0}")]
    Decode(String),

    #[error("{0}")]
    Message(String),
}

pub type DataResult<T> = Result<T, DataError>;
