//! Axum/Tower HTTP runtime for Forge (ADR-025).
//!
//! Owns WebError, route catalog contributions, Tower middleware, and serve helpers.
//! Business handlers use native Axum extractors and `IntoResponse`.

mod catalog;
mod contribution;
mod error;
mod health;
mod idempotency;
mod listen;
mod metrics;
mod middleware;
mod openapi;
mod origin;
mod realtime;
mod sse;
mod url;
mod validate;

pub use catalog::RouteCatalog;
pub use contribution::{
    normalize_route_path, MemberRouterContribution, PublicRouterContribution, RouterContribution,
};
pub use error::{WebError, WebResult};
pub use forge_contracts::web::{RouteDoc, RouteDocBuilder, RouteDocError};
pub use health::{HealthCheck, HealthReport, HealthStatus, ProbeGate, ReadyReport};
pub use idempotency::{
    idempotency_middleware, Claim, IdempotencyFuture, IdempotencyStore, MemoryIdempotencyStore,
    StoredResponse, COMPLETED_TTL, HEADER as IDEMPOTENCY_HEADER, LEASE, REPLAY_HEADER,
};
pub use listen::HttpListenConfig;
pub use metrics::{
    install_metrics, installed_metrics, record_domain_event, record_domain_failure,
    record_job_enqueued, record_job_finished, record_job_started, set_jobs_backlog,
    set_oldest_pending_seconds, set_schedule_lag_seconds, Metrics, DOMAIN_DELIVERY, DOMAIN_JOB,
    DOMAIN_LOGIN, DOMAIN_SCHEDULE, DOMAIN_WEBHOOK,
};
pub use middleware::{
    access_log_middleware, cors_middleware, rate_limit_middleware, request_id_middleware,
    security_headers_middleware, timeout_middleware, trusted_client_ip, AccessLogRecord,
    AccessLogSink, CorsConfig, RateLimitConfig, RequestId, TracingAccessLog,
};
pub use openapi::{OpenApiBuilder, OpenApiError, OpenApiInfo, OperationDoc};
pub use origin::OriginPolicy;
pub use realtime::should_compress;
pub use sse::SseEvent;
pub use url::{UrlError, UrlGenerator};
pub use validate::{rules, RequestValidate, ValidatedJson, ValidationError};

use axum::extract::DefaultBodyLimit;
use axum::Router;
use std::net::SocketAddr;
use std::time::Duration;
use tokio::net::TcpListener;
use tower_http::compression::predicate::{NotForContentType, Predicate, SizeAbove};
use tower_http::compression::CompressionLayer;

#[derive(Clone, Copy, Debug)]
struct RealtimeCompressPredicate;

impl Predicate for RealtimeCompressPredicate {
    fn should_compress<B>(&self, response: &http::Response<B>) -> bool
    where
        B: http_body::Body,
    {
        should_compress(response.status(), response.version(), response.headers())
    }
}
/// Default max request body accepted by the server (2 MiB).
pub const DEFAULT_MAX_BODY_BYTES: usize = 2 * 1024 * 1024;

/// How readiness behaves around graceful shutdown (ADR-024).
#[derive(Clone, Debug)]
pub struct ShutdownPolicy {
    pub mark_ready_on_start: bool,
    pub pre_drain: Duration,
}

impl Default for ShutdownPolicy {
    fn default() -> Self {
        Self {
            mark_ready_on_start: true,
            pre_drain: Duration::ZERO,
        }
    }
}

impl ShutdownPolicy {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn pre_drain(mut self, delay: Duration) -> Self {
        self.pre_drain = delay;
        self
    }
}

/// Apply default body limit + compression to a fully assembled Axum router.
pub fn prepare_router(app: Router, max_body_bytes: usize) -> Router {
    let predicate = SizeAbove::new(32)
        .and(NotForContentType::new("text/event-stream"))
        .and(RealtimeCompressPredicate);
    app.layer(DefaultBodyLimit::max(max_body_bytes))
        .layer(CompressionLayer::new().compress_when(predicate))
}

/// Bind `addr` and serve until Ctrl-C (or platform equivalent).
pub async fn serve(addr: SocketAddr, app: Router) -> std::io::Result<()> {
    serve_with_shutdown(addr, app, shutdown_signal()).await
}

/// Serve with [`ProbeGate`]: ready=true on start, ready=false when stop is signaled.
pub async fn serve_with_probes(
    addr: SocketAddr,
    app: Router,
    probes: ProbeGate,
) -> std::io::Result<()> {
    serve_with_probes_policy(addr, app, probes, ShutdownPolicy::default()).await
}

/// Like [`serve_with_probes`] with an explicit [`ShutdownPolicy`].
pub async fn serve_with_probes_policy(
    addr: SocketAddr,
    app: Router,
    probes: ProbeGate,
    policy: ShutdownPolicy,
) -> std::io::Result<()> {
    if policy.mark_ready_on_start {
        probes.set_ready(true);
    }
    let gate = probes.clone();
    let pre_drain = policy.pre_drain;
    serve_with_shutdown(addr, app, async move {
        shutdown_signal().await;
        gate.set_ready(false);
        if !pre_drain.is_zero() {
            tokio::time::sleep(pre_drain).await;
        }
    })
    .await
}

/// Bind `addr` and serve until `shutdown` completes.
pub async fn serve_with_shutdown(
    addr: SocketAddr,
    app: Router,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    let listener = TcpListener::bind(addr).await?;
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown)
    .await
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};

        let terminate = async {
            match signal(SignalKind::terminate()) {
                Ok(mut sig) => {
                    sig.recv().await;
                }
                Err(_) => std::future::pending::<()>().await,
            }
        };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
