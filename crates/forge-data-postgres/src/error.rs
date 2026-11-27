use forge_data::DataError;
use thiserror::Error;

pub type PgAdaptResult<T> = Result<T, PgAdaptError>;

#[derive(Debug, Error)]
pub enum PgAdaptError {
    #[error(transparent)]
    Data(#[from] DataError),

    #[error("sqlx: {0}")]
    Sqlx(#[from] sqlx::Error),
}

impl From<PgAdaptError> for DataError {
    fn from(value: PgAdaptError) -> Self {
        match value {
            PgAdaptError::Data(e) => e,
            PgAdaptError::Sqlx(e) => DataError::Message(e.to_string()),
        }
    }
}
