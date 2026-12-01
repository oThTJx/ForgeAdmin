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

    #[error("migration checksum mismatch for version {version}")]
    ChecksumMismatch { version: i64 },

    #[error("migration checksum missing for version {version}; backfill required")]
    MissingChecksum { version: i64 },

    #[error("{0}")]
    Message(String),
}

pub type DataResult<T> = Result<T, DataError>;
