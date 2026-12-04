//! Stable data-layer errors.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum DataError {
    #[error("not found")]
    NotFound,

    #[error("constraint: {0}")]
    Constraint(String),

    /// SQLSTATE 23505 (unique_violation).
    #[error("unique violation: {0}")]
    UniqueViolation(String),

    /// SQLSTATE 23503 (foreign_key_violation).
    #[error("foreign key violation: {0}")]
    ForeignKeyViolation(String),

    #[error("transaction: {0}")]
    Transaction(String),

    #[error("decode: {0}")]
    Decode(String),

    /// Database unavailable / connectivity (HTTP 503).
    #[error("unavailable: {0}")]
    Unavailable(String),

    #[error("migration checksum mismatch for version {version}")]
    ChecksumMismatch { version: i64 },

    #[error("migration checksum missing for version {version}; backfill required")]
    MissingChecksum { version: i64 },

    #[error("{0}")]
    Message(String),
}

pub type DataResult<T> = Result<T, DataError>;
