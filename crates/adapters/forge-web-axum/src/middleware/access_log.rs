use axum::extract::Request;
use axum::middleware::Next;
use axum::response::Response;
use http::{Method, StatusCode};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::RequestId;

#[derive(Debug, Clone)]
pub struct AccessLogRecord {
    pub method: Method,
    pub path: String,
    pub status: StatusCode,
    pub duration: Duration,
    pub request_id: Option<String>,
}

pub trait AccessLogSink: Send + Sync {
    fn log(&self, record: AccessLogRecord);
}

#[derive(Debug, Default)]
pub struct TracingAccessLog;

impl AccessLogSink for TracingAccessLog {
    fn log(&self, record: AccessLogRecord) {
        tracing::info!(
            method = %record.method,
            path = %record.path,
            status = %record.status.as_u16(),
            duration_ms = record.duration.as_millis() as u64,
            request_id = record.request_id.as_deref().unwrap_or("-"),
            "access"
        );
    }
}

pub async fn access_log_middleware(
    sink: Arc<dyn AccessLogSink>,
    req: Request,
    next: Next,
) -> Response {
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let request_id = req.extensions().get::<RequestId>().map(|id| id.0.clone());
    let started = Instant::now();
    let response = next.run(req).await;
    sink.log(AccessLogRecord {
        method,
        path,
        status: response.status(),
        duration: started.elapsed(),
        request_id,
    });
    response
}
