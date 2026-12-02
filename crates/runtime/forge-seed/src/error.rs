use thiserror::Error;

pub type SeedResult<T> = Result<T, SeedError>;

#[derive(Debug, Error)]
pub enum SeedError {
    #[error("duplicate seeder id: {0}")]
    DuplicateId(String),
    #[error("unknown seeder id: {0}")]
    UnknownId(String),
    #[error("checksum changed for {id} v{version}; use force to re-run")]
    ChecksumChanged { id: String, version: u64 },
    #[error("seeder {id} failed: {message}")]
    RunFailed { id: String, message: String },
    #[error("ledger error: {0}")]
    Ledger(String),
    #[error("{0}")]
    Other(String),
}
