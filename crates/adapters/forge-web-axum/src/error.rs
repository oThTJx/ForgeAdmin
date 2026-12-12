use axum::response::IntoResponse;
use forge_contracts::web::ValidationIssue;
use http::StatusCode;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum WebError {
    #[error("bad request: {0}")]
    BadRequest(String),

    #[error("unprocessable: {0}")]
    Unprocessable(String),

    #[error("validation failed")]
    Validation(Vec<ValidationIssue>),

    #[error("not found")]
    NotFound,

    #[error("method not allowed")]
    MethodNotAllowed,

    #[error("unauthorized: {0}")]
    Unauthorized(String),

    /// Wrong username/password (or equivalent) — still HTTP 401, distinct machine code.
    #[error("invalid credentials")]
    InvalidCredentials,

    #[error("forbidden: {0}")]
    Forbidden(String),

    #[error("conflict: {0}")]
    Conflict(String),

    #[error("too many requests: {0}")]
    TooManyRequests(String),

    #[error("payload too large: {0}")]
    PayloadTooLarge(String),

    #[error("request timeout: {0}")]
    RequestTimeout(String),

    #[error("gateway timeout: {0}")]
    GatewayTimeout(String),

    #[error("unavailable: {0}")]
    Unavailable(String),

    #[error("bad gateway: {0}")]
    BadGateway(String),

    #[error("internal: {0}")]
    Internal(String),
}

impl WebError {
    pub fn status(&self) -> StatusCode {
        match self {
            Self::BadRequest(_) | Self::Validation(_) => StatusCode::BAD_REQUEST,
            Self::Unprocessable(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::MethodNotAllowed => StatusCode::METHOD_NOT_ALLOWED,
            Self::Unauthorized(_) | Self::InvalidCredentials => StatusCode::UNAUTHORIZED,
            Self::Forbidden(_) => StatusCode::FORBIDDEN,
            Self::Conflict(_) => StatusCode::CONFLICT,
            Self::TooManyRequests(_) => StatusCode::TOO_MANY_REQUESTS,
            Self::PayloadTooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
            Self::RequestTimeout(_) => StatusCode::REQUEST_TIMEOUT,
            Self::GatewayTimeout(_) => StatusCode::GATEWAY_TIMEOUT,
            Self::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
            Self::BadGateway(_) => StatusCode::BAD_GATEWAY,
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    /// Stable machine code for JSON error envelopes (ADR-020).
    pub fn code(&self) -> &'static str {
        match self {
            Self::BadRequest(_) => "bad_request",
            Self::Unprocessable(_) => "unprocessable",
            Self::Validation(_) => "validation_failed",
            Self::NotFound => "not_found",
            Self::MethodNotAllowed => "method_not_allowed",
            Self::Unauthorized(_) => "unauthorized",
            Self::InvalidCredentials => "invalid_credentials",
            Self::Forbidden(_) => "forbidden",
            Self::Conflict(_) => "conflict",
            Self::TooManyRequests(_) => "too_many_requests",
            Self::PayloadTooLarge(_) => "payload_too_large",
            Self::RequestTimeout(_) => "request_timeout",
            Self::GatewayTimeout(_) => "gateway_timeout",
            Self::Unavailable(_) => "unavailable",
            Self::BadGateway(_) => "bad_gateway",
            Self::Internal(_) => "internal",
        }
    }

    /// Client-facing message. Internal details are not exposed.
    pub fn message(&self) -> String {
        match self {
            Self::Internal(_) => "internal error".into(),
            Self::Validation(_) => "validation failed".into(),
            other => other.to_string(),
        }
    }

    pub fn validation_issues(&self) -> Option<&[ValidationIssue]> {
        match self {
            Self::Validation(issues) => Some(issues.as_slice()),
            _ => None,
        }
    }

    pub fn detail(&self) -> String {
        self.to_string()
    }
}

pub type WebResult<T> = Result<T, WebError>;

impl IntoResponse for WebError {
    fn into_response(self) -> axum::response::Response {
        if matches!(self, Self::Internal(_)) {
            tracing::error!(detail = %self.detail(), "request failed with internal error");
        }
        let mut body = serde_json::json!({
            "error": self.message(),
            "code": self.code(),
            "message": self.message(),
        });
        if let Some(issues) = self.validation_issues() {
            body["details"] = serde_json::json!({ "validation": issues });
        }
        (self.status(), axum::Json(body)).into_response()
    }
}
