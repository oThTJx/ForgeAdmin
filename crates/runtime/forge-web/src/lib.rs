//! HTTP-agnostic Web Runtime (ADR-005 / ADR-016 019). No Axum types in the public API.

mod contribution;
mod error;
mod extensions;
mod extract;
mod handler;
mod health;
mod idempotency;
mod inject;
mod listen;
mod metrics;
mod middleware;
mod openapi;
mod origin;
mod request;
mod request_context;
mod response;
mod router;
mod server;
mod sse;
mod stream;
mod url;
mod validate;
mod websocket;

pub use contribution::{PublicRouterContribution, RouterContribution};
pub use error::{WebError, WebResult};
pub use extensions::Extensions;
pub use extract::{
    percent_decode, FromRequest, FromRequestParts, Headers, Json, Path, PeerAddr, Query,
};
pub use forge_contracts::web::{RouteDoc, RouteDocBuilder, RouteDocError};
pub use handler::{ErasedHandler, HandlerFn, HandlerFnBody};
pub use health::{HealthCheck, HealthReport, HealthStatus, ProbeGate, ReadyReport};
pub use idempotency::{
    Claim, IdempotencyFuture, IdempotencyMiddleware, IdempotencyStore, MemoryIdempotencyStore,
    StoredResponse, COMPLETED_TTL, LEASE,
};
pub use inject::Inject;
pub use listen::HttpListenConfig;
pub use metrics::{
    install_metrics, record_domain_failure, Metrics, DOMAIN_DELIVERY, DOMAIN_JOB, DOMAIN_LOGIN,
    DOMAIN_WEBHOOK,
};
pub use middleware::{
    AccessLogMiddleware, AccessLogRecord, AccessLogSink, CorsMiddleware, Middleware,
    MiddlewareFuture, Next, RateLimitMiddleware, RequestId, RequestIdMiddleware,
    SecurityHeadersMiddleware, StderrAccessLog, TimeoutMiddleware, TracingAccessLog,
};
pub use openapi::{OpenApiBuilder, OpenApiError, OpenApiInfo, OperationDoc};
pub use origin::OriginPolicy;
pub use request::{Method, RequestParts, WebRequest};
pub use request_context::{HttpRequestContext, RequestTraceContext};
pub use response::{IntoResponse, ResponseBody, WebResponse};
pub use router::{Route, Router};
pub use server::{execute_request, request_env};
pub use sse::SseEvent;
pub use stream::{ByteStream, WebUpgrade};
pub use url::{UrlError, UrlGenerator};
pub use validate::{rules, RequestValidate, ValidatedJson, ValidationError};
pub use websocket::{
    WebSocketConnection, WebSocketFuture, WebSocketHandler, WebSocketMessage, WebSocketUpgrade,
    WebSocketUpgradePort,
};

use forge_kernel::context::RequestContext;
use forge_kernel::core::Identity;
use forge_kernel::di::{Container, Scope};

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
