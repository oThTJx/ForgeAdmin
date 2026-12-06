use thiserror::Error;

#[derive(Debug, Error)]
pub enum AuthError {
    #[error("invalid credentials")]
    InvalidCredentials,

    #[error("unauthorized: {0}")]
    Unauthorized(&'static str),

    #[error("forbidden: {0}")]
    Forbidden(&'static str),

    #[error("user not found")]
    UserNotFound,

    #[error("too many failed attempts; retry after {retry_after_secs}s")]
    Locked { retry_after_secs: u64 },

    #[error("{0}")]
    Message(String),
}

#[cfg(feature = "web")]
impl From<AuthError> for forge_web::WebError {
    fn from(value: AuthError) -> Self {
        match value {
            AuthError::InvalidCredentials | AuthError::UserNotFound => {
                forge_web::WebError::InvalidCredentials
            }
            AuthError::Unauthorized(msg) => {
                forge_web::WebError::Unauthorized(msg.to_string())
            }
            AuthError::Forbidden(code) => forge_web::WebError::Forbidden(code.to_string()),
            AuthError::Locked { retry_after_secs } => {
                forge_web::WebError::TooManyRequests(format!("retry after {retry_after_secs}s"))
            }
            AuthError::Message(m) => forge_web::WebError::Internal(m),
        }
    }
}

pub type AuthResult<T> = Result<T, AuthError>;
