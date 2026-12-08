use forge_contracts::data::DataError;
use forge_contracts::web::ValidationIssue;
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AdminError {
    #[error("forbidden: {0}")]
    Forbidden(&'static str),

    #[error("resource not found: {0}")]
    ResourceNotFound(String),

    #[error("record not found")]
    RecordNotFound,

    #[error("conflict: {0}")]
    Conflict(String),

    #[error("unknown action: {0}")]
    UnknownAction(String),

    #[error("bad request: {0}")]
    BadRequest(String),

    #[error("validation failed")]
    Validation(Vec<ValidationIssue>),

    #[error("unavailable: {0}")]
    Unavailable(String),

    #[error("{0}")]
    Message(String),
}

pub type AdminResult<T> = Result<T, AdminError>;

impl AdminError {
    /// Map data-layer errors into the Admin HTTP taxonomy.
    pub fn from_data(err: DataError) -> Self {
        match err {
            DataError::NotFound => Self::RecordNotFound,
            DataError::UniqueViolation(m) => Self::Conflict(m),
            DataError::ForeignKeyViolation(m) => Self::BadRequest(m),
            DataError::Unavailable(m) => Self::Unavailable(m),
            DataError::Constraint(m) => Self::Conflict(m),
            other => Self::Message(other.to_string()),
        }
    }

    /// Map `sqlx` errors when the postgres feature is enabled.
    #[cfg(feature = "postgres")]
    pub fn from_sqlx(err: &sqlx::Error) -> Self {
        match err {
            sqlx::Error::Database(db) => match db.code().as_deref() {
                Some("23505") => Self::Conflict(err.to_string()),
                Some("23503") => Self::BadRequest(err.to_string()),
                Some(
                    "08000" | "08001" | "08003" | "08004" | "08006" | "57P01" | "57P02" | "57P03",
                ) => Self::Unavailable(err.to_string()),
                _ => Self::Message(err.to_string()),
            },
            sqlx::Error::PoolTimedOut | sqlx::Error::PoolClosed => {
                Self::Unavailable(err.to_string())
            }
            sqlx::Error::Io(_) | sqlx::Error::Tls(_) => Self::Unavailable(err.to_string()),
            other => Self::Message(other.to_string()),
        }
    }
}

impl From<DataError> for AdminError {
    fn from(value: DataError) -> Self {
        Self::from_data(value)
    }
}

#[cfg(feature = "web")]
impl From<AdminError> for forge_web_axum::WebError {
    fn from(value: AdminError) -> Self {
        match value {
            AdminError::Forbidden(code) => forge_web_axum::WebError::Forbidden(code.to_string()),
            AdminError::ResourceNotFound(_) | AdminError::RecordNotFound => {
                forge_web_axum::WebError::NotFound
            }
            AdminError::Conflict(m) => forge_web_axum::WebError::Conflict(m),
            AdminError::UnknownAction(a) | AdminError::BadRequest(a) => {
                forge_web_axum::WebError::BadRequest(a)
            }
            AdminError::Validation(issues) => forge_web_axum::WebError::Validation(issues),
            AdminError::Unavailable(m) => forge_web_axum::WebError::Unavailable(m),
            AdminError::Message(m) => forge_web_axum::WebError::Internal(m),
        }
    }
}
