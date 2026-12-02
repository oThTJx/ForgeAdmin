use crate::error::WebError;
use bytes::Bytes;
use http::{HeaderMap, StatusCode};

#[derive(Clone, Debug)]
pub enum ResponseBody {
    Empty,
    Bytes(Bytes),
}

#[derive(Clone, Debug)]
pub struct WebResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: ResponseBody,
}

impl WebResponse {
    pub fn new(status: StatusCode) -> Self {
        Self {
            status,
            headers: HeaderMap::new(),
            body: ResponseBody::Empty,
        }
    }

    pub fn json<T: serde::Serialize>(status: StatusCode, value: &T) -> Result<Self, WebError> {
        let bytes = serde_json::to_vec(value).map_err(|e| WebError::Internal(e.to_string()))?;
        let mut headers = HeaderMap::new();
        headers.insert(
            http::header::CONTENT_TYPE,
            http::HeaderValue::from_static("application/json"),
        );
        Ok(Self {
            status,
            headers,
            body: ResponseBody::Bytes(Bytes::from(bytes)),
        })
    }

    pub fn from_error(err: &WebError) -> Self {
        // ADR-020: structured envelope; keep top-level `error` string for older clients.
        // Internal details stay in logs via `detail()`, not the JSON body.
        if matches!(err, WebError::Internal(_) | WebError::Di(_)) {
            tracing::error!(detail = %err.detail(), "request failed with internal error");
        }
        let mut body = serde_json::json!({
            "error": err.message(),
            "code": err.code(),
            "message": err.message(),
        });
        if let Some(issues) = err.validation_issues() {
            body["details"] = serde_json::json!({ "validation": issues });
        }
        Self::json(err.status(), &body).unwrap_or_else(|_| Self::new(err.status()))
    }
}

pub trait IntoResponse {
    fn into_response(self) -> WebResponse;
}

impl IntoResponse for WebResponse {
    fn into_response(self) -> WebResponse {
        self
    }
}

impl<T: IntoResponse> IntoResponse for Result<T, WebError> {
    fn into_response(self) -> WebResponse {
        match self {
            Ok(v) => v.into_response(),
            Err(e) => WebResponse::from_error(&e),
        }
    }
}
