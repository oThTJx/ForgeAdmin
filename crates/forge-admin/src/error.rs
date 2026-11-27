use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AdminError {
    #[error("forbidden: {0}")]
    Forbidden(&'static str),

    #[error("resource not found: {0}")]
    ResourceNotFound(String),

    #[error("record not found")]
    RecordNotFound,

    #[error("unknown action: {0}")]
    UnknownAction(String),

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
            AdminError::UnknownAction(a) => forge_web::WebError::BadRequest(a),
            AdminError::Message(m) => forge_web::WebError::Internal(m),
        }
    }
}
