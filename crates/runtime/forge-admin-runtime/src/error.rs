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

    #[error("{0}")]
    Message(String),
}

pub type AdminResult<T> = Result<T, AdminError>;

#[cfg(feature = "web")]
impl From<AdminError> for forge_web::WebError {
    fn from(value: AdminError) -> Self {
        match value {
            AdminError::Forbidden(code) => forge_web::WebError::Forbidden(code.to_string()),
            AdminError::ResourceNotFound(_) | AdminError::RecordNotFound => {
                forge_web::WebError::NotFound
            }
            AdminError::Conflict(m) => forge_web::WebError::Conflict(m),
            AdminError::UnknownAction(a) | AdminError::BadRequest(a) => {
                forge_web::WebError::BadRequest(a)
            }
            // Task 4 replaces this with WebError::Validation; keep envelope compileable now.
            AdminError::Validation(issues) => {
                let msg = issues
                    .first()
                    .map(|i| format!("{}: {}", i.field, i.message))
                    .unwrap_or_else(|| "validation failed".into());
                forge_web::WebError::BadRequest(msg)
            }
            AdminError::Message(m) => forge_web::WebError::Internal(m),
        }
    }
}
