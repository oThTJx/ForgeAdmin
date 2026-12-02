use crate::error::WebError;
use crate::sse::{encode_sse_stream, SseEvent};
use crate::stream::{ByteStream, WebUpgrade};
use bytes::Bytes;
use futures_util::Stream;
use http::{HeaderMap, HeaderValue, StatusCode};
use std::pin::Pin;

pub enum ResponseBody {
    Empty,
    Bytes(Bytes),
    Stream(ByteStream),
    Upgrade(WebUpgrade),
}

impl ResponseBody {
    /// Idempotency may only store empty/bytes bodies.
    pub fn is_replayable(&self) -> bool {
        matches!(self, Self::Empty | Self::Bytes(_))
    }
}

impl std::fmt::Debug for ResponseBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => f.write_str("Empty"),
            Self::Bytes(b) => f.debug_tuple("Bytes").field(&b.len()).finish(),
            Self::Stream(_) => f.write_str("Stream(..)"),
            Self::Upgrade(u) => f.debug_tuple("Upgrade").field(u).finish(),
        }
    }
}

#[derive(Debug)]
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
            HeaderValue::from_static("application/json"),
        );
        Ok(Self {
            status,
            headers,
            body: ResponseBody::Bytes(Bytes::from(bytes)),
        })
    }

    pub fn stream(stream: ByteStream) -> Self {
        Self {
            status: StatusCode::OK,
            headers: HeaderMap::new(),
            body: ResponseBody::Stream(stream),
        }
    }

    pub fn sse(
        events: Pin<Box<dyn Stream<Item = Result<SseEvent, WebError>> + Send + 'static>>,
    ) -> Self {
        let mut headers = HeaderMap::new();
        headers.insert(
            http::header::CONTENT_TYPE,
            HeaderValue::from_static("text/event-stream"),
        );
        headers.insert(
            http::header::CACHE_CONTROL,
            HeaderValue::from_static("no-store"),
        );
        headers.insert(
            http::HeaderName::from_static("x-accel-buffering"),
            HeaderValue::from_static("no"),
        );
        Self {
            status: StatusCode::OK,
            headers,
            body: ResponseBody::Stream(encode_sse_stream(events)),
        }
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
