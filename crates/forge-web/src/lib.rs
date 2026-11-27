//! HTTP-agnostic Web Runtime (ADR-005 / ADR-016–019). No Axum types in the public API.

mod contribution;
mod error;
mod extensions;
mod extract;
mod handler;
mod health;
mod inject;
mod listen;
mod middleware;
mod openapi;
mod request;
mod response;
mod router;
mod server;
mod validate;

pub use contribution::WebContribution;
pub use error::{WebError, WebResult};
pub use extensions::Extensions;
pub use extract::{FromRequest, FromRequestParts, Json, Path, Query};
pub use handler::{ErasedHandler, HandlerFn, HandlerFnBody};
pub use health::{HealthCheck, HealthReport, HealthStatus, ProbeGate, ReadyReport};
pub use inject::Inject;
pub use listen::HttpListenConfig;
pub use middleware::{
    AccessLogMiddleware, AccessLogRecord, AccessLogSink, CorsMiddleware, Middleware,
    MiddlewareFuture, Next, RateLimitMiddleware, RequestId, RequestIdMiddleware,
    SecurityHeadersMiddleware, StderrAccessLog, TimeoutMiddleware, TracingAccessLog,
};
pub use openapi::{OpenApiBuilder, OpenApiInfo, OperationDoc};
pub use request::{Method, RequestParts, WebRequest};
pub use response::{IntoResponse, ResponseBody, WebResponse};
pub use router::{Route, Router};
pub use server::{execute_request, request_env};
pub use validate::{rules, RequestValidate, ValidatedJson, ValidationError};

use forge_context::RequestContext;
use forge_core::Identity;
use forge_di::{Container, Scope};

/// Per-request bag: parts + body + DI scope + identity context.
pub struct RequestEnv {
    pub parts: RequestParts,
    pub body: bytes::Bytes,
    pub scope: Scope,
    pub container: Container,
    pub request_ctx: RequestContext,
    pub extensions: Extensions,
}

impl RequestEnv {
    pub fn new(
        parts: RequestParts,
        body: bytes::Bytes,
        container: Container,
        scope: Scope,
    ) -> Self {
        Self {
            parts,
            body,
            scope,
            container,
            request_ctx: RequestContext::new(None),
            extensions: Extensions::new(),
        }
    }

    pub fn set_identity(&mut self, identity: Identity) {
        self.request_ctx.identity = Some(identity);
    }
}
