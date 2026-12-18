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

    #[error("bad request: {0}")]
    BadRequest(&'static str),

    #[error("too many failed attempts; retry after {retry_after_secs}s")]
    Locked { retry_after_secs: u64 },

    #[error("{0}")]
    Message(String),
}

#[cfg(feature = "web")]
impl From<AuthError> for forge_web_axum::WebError {
    fn from(value: AuthError) -> Self {
        match value {
            AuthError::InvalidCredentials | AuthError::UserNotFound => {
                forge_web_axum::WebError::InvalidCredentials
            }
            AuthError::Unauthorized(msg) => forge_web_axum::WebError::Unauthorized(msg.to_string()),
            AuthError::Forbidden(code) => forge_web_axum::WebError::Forbidden(code.to_string()),
            AuthError::Locked { retry_after_secs } => forge_web_axum::WebError::TooManyRequests(
                format!("retry after {retry_after_secs}s"),
            ),
            AuthError::BadRequest(code) => forge_web_axum::WebError::BadRequest(code.to_string()),
            AuthError::Message(m) => forge_web_axum::WebError::Internal(m),
        }
    }
}

pub type AuthResult<T> = Result<T, AuthError>;
