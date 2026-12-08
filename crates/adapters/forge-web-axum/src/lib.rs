//! Axum ↔ forge-web bridge. Business handlers must use `forge-web` extractors only.
//!
//! ADR-022: `serve` / `serve_with_shutdown` for graceful process exit.
//! ADR-023: configurable request body limit → `WebError::PayloadTooLarge`.
//! ADR-024: `serve_with_probes` flips readiness on shutdown; optional pre-drain delay.

mod realtime;

pub use realtime::{ConnectionRegistry, RealtimeLimits, SharedAxumUpgradePort};

use axum::body::Body;
use axum::extract::{RawPathParams, Request, State};
use axum::response::Response;
use axum::routing::MethodRouter;
use forge_kernel::di::Container;
use forge_web::{
    execute_handler_request, execute_matched_request, request_env, ErasedHandler, Method,
    ProbeGate, RequestEnv, RequestParts, ResponseBody, Route, Router, WebError, WebResponse,
    WebSocketUpgradePort,
};
use realtime::{
    extract_axum_ws, finish_ws_upgrade, is_websocket_upgrade, should_compress, stream_body,
    AdapterUpgrade,
};
use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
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

/// Default max request body accepted by the Axum adapter (2 MiB).
pub const DEFAULT_MAX_BODY_BYTES: usize = 2 * 1024 * 1024;

/// Default time allowed to read a request body (slowloris defense).
pub const DEFAULT_BODY_READ_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone)]
pub struct ForgeAxumState {
    pub container: Container,
    pub router: Router,
    pub max_body_bytes: usize,
    /// Bound the time spent reading a request body (slowloris defense).
    pub body_read_timeout: Duration,
    pub realtime: RealtimeLimits,
    pub connections: ConnectionRegistry,
}

impl ForgeAxumState {
    pub fn new(container: Container, router: Router) -> Self {
        Self {
            container,
            router,
            max_body_bytes: DEFAULT_MAX_BODY_BYTES,
            body_read_timeout: DEFAULT_BODY_READ_TIMEOUT,
            realtime: RealtimeLimits::default(),
            connections: ConnectionRegistry::new(),
        }
    }

    pub fn max_body_bytes(mut self, bytes: usize) -> Self {
        self.max_body_bytes = bytes;
        self
    }

    pub fn body_read_timeout(mut self, timeout: Duration) -> Self {
        self.body_read_timeout = timeout;
        self
    }

    pub fn realtime(mut self, limits: RealtimeLimits) -> Self {
        self.realtime = limits;
        self
    }

    pub fn connections(mut self, connections: ConnectionRegistry) -> Self {
        self.connections = connections;
        self
    }
}

async fn fallback_handler(State(state): State<ForgeAxumState>, req: Request) -> Response {
    match dispatch(
        state,
        req,
        HashMap::new(),
        DispatchTarget::Handler {
            handler: Arc::new(NotFoundHandler),
            pattern: Arc::from(UNMATCHED),
        },
    )
    .await
    {
        Ok(resp) => resp,
        Err(e) => to_axum_response(WebResponse::from_error(&WebError::Internal(e))),
    }
}

enum DispatchTarget {
    Route(Route),
    Handler {
        handler: Arc<dyn ErasedHandler>,
        pattern: Arc<str>,
    },
}

async fn dispatch(
    state: ForgeAxumState,
    req: Request,
    path_params: HashMap<String, String>,
    target: DispatchTarget,
) -> Result<Response, String> {
    // Socket peer from `into_make_service_with_connect_info`; absent under
    // `oneshot` in tests, where rate limiting falls back to a shared bucket.
    let peer = req
        .extensions()
        .get::<axum::extract::ConnectInfo<SocketAddr>>()
        .map(|c| c.0);
    let (parts, body) = req.into_parts();

    let mut ws_port: Option<Arc<dyn WebSocketUpgradePort>> = None;
    let (parts, bytes) = if is_websocket_upgrade(&parts) {
        // Do not buffer the upgrade body; extract Axum's WebSocketUpgrade instead.
        let (parts, upgrade) = extract_axum_ws(parts).await.map_err(|e| e.to_string())?;
        ws_port = Some(Arc::new(SharedAxumUpgradePort::new(
            upgrade,
            state.realtime.clone(),
            state.connections.clone(),
        )));
        (parts, bytes::Bytes::new())
    } else {
        let read = axum::body::to_bytes(body, state.max_body_bytes);
        let bytes = match tokio::time::timeout(state.body_read_timeout, read).await {
            Ok(Ok(b)) => b,
            Ok(Err(_)) => {
                let err = WebError::PayloadTooLarge(format!(
                    "body exceeds {} bytes",
                    state.max_body_bytes
                ));
                return Ok(to_axum_response(WebResponse::from_error(&err)));
            }
            Err(_) => {
                let err = WebError::RequestTimeout(format!(
                    "body read exceeded {:?}",
                    state.body_read_timeout
                ));
                return Ok(to_axum_response(WebResponse::from_error(&err)));
            }
        };
        (parts, bytes)
    };

    let forge_parts = RequestParts {
        method: parts.method,
        uri: parts.uri,
        headers: parts.headers,
        path_params,
        peer,
    };

    let mut env =
        request_env(state.container.clone(), forge_parts, bytes).map_err(|e| e.to_string())?;
    if let Some(port) = ws_port {
        env.extensions.insert(port);
    }
    #[cfg(feature = "otel")]
    let mut trace = trace::begin(&env.parts);
    let execute = async {
        match target {
            DispatchTarget::Route(route) => {
                execute_matched_request(&state.router, &route, &mut env).await
            }
            DispatchTarget::Handler { handler, pattern } => {
                execute_handler_request(&state.router, handler, &mut env, &pattern).await
            }
        }
    };
    #[cfg(feature = "otel")]
    let web_resp = {
        use tracing::Instrument;
        execute.instrument(trace.span.clone()).await
    };
    #[cfg(not(feature = "otel"))]
    let web_resp = execute.await;
    #[cfg(feature = "otel")]
    let web_resp = trace::finish(&mut trace, web_resp);
    Ok(to_axum_response(web_resp))
}

fn to_axum_response(resp: WebResponse) -> Response {
    match resp.body {
        ResponseBody::Upgrade(upgrade) => match upgrade.into_inner::<AdapterUpgrade>() {
            Some(AdapterUpgrade::Pending(pending)) => finish_ws_upgrade(*pending),
            Some(AdapterUpgrade::Duplicate) => Response::builder()
                .status(http::StatusCode::BAD_REQUEST)
                .body(Body::from("upgrade already accepted"))
                .unwrap_or_else(|_| Response::new(Body::empty())),
            None => Response::builder()
                .status(http::StatusCode::INTERNAL_SERVER_ERROR)
                .body(Body::from("unknown upgrade payload"))
                .unwrap_or_else(|_| Response::new(Body::empty())),
        },
        other => {
            let body = match other {
                ResponseBody::Empty => Body::empty(),
                ResponseBody::Bytes(b) => Body::from(b),
                ResponseBody::Stream(stream) => stream_body(stream),
                ResponseBody::Upgrade(_) => unreachable!("handled above"),
            };
            let mut builder = Response::builder().status(resp.status);
            for (k, v) in resp.headers.iter() {
                builder = builder.header(k, v);
            }
            builder.body(body).unwrap_or_else(|_| {
                Response::builder()
                    .status(http::StatusCode::INTERNAL_SERVER_ERROR)
                    .body(Body::empty())
                    .expect("empty body")
            })
        }
    }
}

/// How readiness behaves around graceful shutdown (ADR-024).
#[derive(Clone, Debug)]
pub struct ShutdownPolicy {
    /// Mark ready immediately when serve starts.
    pub mark_ready_on_start: bool,
    /// After the stop signal, sleep before completing shutdown so LBs can drain.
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

/// Bind `addr` and serve until Ctrl-C (or platform equivalent).
pub async fn serve(addr: SocketAddr, state: ForgeAxumState) -> std::io::Result<()> {
    serve_with_shutdown(addr, state, shutdown_signal()).await
}

/// Serve with [`ProbeGate`]: ready=true on start, ready=false when stop is signaled.
pub async fn serve_with_probes(
    addr: SocketAddr,
    state: ForgeAxumState,
    probes: ProbeGate,
) -> std::io::Result<()> {
    serve_with_probes_policy(addr, state, probes, ShutdownPolicy::default()).await
}

/// Like [`serve_with_probes`] with an explicit [`ShutdownPolicy`].
pub async fn serve_with_probes_policy(
    addr: SocketAddr,
    state: ForgeAxumState,
    probes: ProbeGate,
    policy: ShutdownPolicy,
) -> std::io::Result<()> {
    if policy.mark_ready_on_start {
        probes.set_ready(true);
    }
    let gate = probes.clone();
    let pre_drain = policy.pre_drain;
    serve_with_shutdown(addr, state, async move {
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
    state: ForgeAxumState,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    let listener = TcpListener::bind(addr).await?;
    let app = build_router(state);
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown)
    .await
}

pub fn build_router(state: ForgeAxumState) -> axum::Router {
    let predicate = SizeAbove::new(32)
        .and(NotForContentType::new("text/event-stream"))
        .and(RealtimeCompressPredicate);
    let mut app = axum::Router::new();
    let mut by_pattern: BTreeMap<Arc<str>, Vec<Route>> = BTreeMap::new();
    for route in state.router.routes() {
        by_pattern
            .entry(route.pattern.clone())
            .or_default()
            .push(route.clone());
    }

    for (pattern, routes) in by_pattern {
        let allowed = Arc::new(allowed_methods(&routes));
        let mut methods = MethodRouter::<ForgeAxumState>::new();
        for route in routes {
            let dispatch_route = route.clone();
            let endpoint =
                move |State(state): State<ForgeAxumState>, params: RawPathParams, req: Request| {
                    let route = dispatch_route.clone();
                    async move {
                        let params = path_param_map(&params);
                        match dispatch(state, req, params, DispatchTarget::Route(route)).await {
                            Ok(response) => response,
                            Err(error) => to_axum_response(WebResponse::from_error(
                                &WebError::Internal(error),
                            )),
                        }
                    }
                };
            methods = match route.method {
                Method::GET => methods.get(endpoint),
                Method::POST => methods.post(endpoint),
                Method::PUT => methods.put(endpoint),
                Method::PATCH => methods.patch(endpoint),
                Method::DELETE => methods.delete(endpoint),
                Method::HEAD => methods.head(endpoint),
                Method::OPTIONS => methods.options(endpoint),
                Method::TRACE => methods.trace(endpoint),
                Method::CONNECT => methods.connect(endpoint),
                _ => methods,
            };
        }
        let fallback_handler: Arc<dyn ErasedHandler> =
            Arc::new(MethodNotAllowedHandler { allowed });
        let fallback_pattern = pattern.clone();
        methods = methods.fallback(
            move |State(state): State<ForgeAxumState>, params: RawPathParams, req: Request| {
                let handler = fallback_handler.clone();
                let pattern = fallback_pattern.clone();
                async move {
                    let params = path_param_map(&params);
                    match dispatch(
                        state,
                        req,
                        params,
                        DispatchTarget::Handler { handler, pattern },
                    )
                    .await
                    {
                        Ok(response) => response,
                        Err(error) => {
                            to_axum_response(WebResponse::from_error(&WebError::Internal(error)))
                        }
                    }
                }
            },
        );
        app = app.route(pattern.as_ref(), methods);
    }

    app.fallback(fallback_handler)
        .layer(CompressionLayer::new().compress_when(predicate))
        .with_state(state)
}

/// Execute a Forge route collection through Axum's native route tree.
///
/// This helper exists for contract tests that build a [`RequestEnv`] directly.
/// It still uses Axum matching; it does not contain a second path matcher.
pub async fn execute_request(
    container: &Container,
    router: &Router,
    env: RequestEnv,
) -> WebResponse {
    use tower::ServiceExt;

    let parts = env.parts;
    let mut request = Request::builder()
        .method(parts.method)
        .uri(parts.uri)
        .body(Body::from(env.body))
        .expect("request");
    *request.headers_mut() = parts.headers;
    if let Some(peer) = parts.peer {
        request
            .extensions_mut()
            .insert(axum::extract::ConnectInfo(peer));
    }
    let response = build_router(ForgeAxumState::new(container.clone(), router.clone()))
        .oneshot(request)
        .await
        .expect("infallible axum router");
    let status = response.status();
    let headers = response.headers().clone();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("buffer test response");
    WebResponse {
        status,
        headers,
        body: if body.is_empty() {
            ResponseBody::Empty
        } else {
            ResponseBody::Bytes(body)
        },
    }
}

const UNMATCHED: &str = "(unmatched)";

fn path_param_map(params: &RawPathParams) -> HashMap<String, String> {
    params
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

fn allowed_methods(routes: &[Route]) -> Vec<Method> {
    let mut allowed = Vec::new();
    for route in routes {
        if !allowed.contains(&route.method) {
            allowed.push(route.method.clone());
        }
        if route.method == Method::GET && !allowed.contains(&Method::HEAD) {
            allowed.push(Method::HEAD);
        }
    }
    allowed
}

struct NotFoundHandler;

impl ErasedHandler for NotFoundHandler {
    fn call<'a>(
        &'a self,
        _env: &'a mut forge_web::RequestEnv,
    ) -> Pin<Box<dyn Future<Output = WebResponse> + Send + 'a>> {
        Box::pin(async move { WebResponse::from_error(&WebError::NotFound) })
    }
}

struct MethodNotAllowedHandler {
    allowed: Arc<Vec<Method>>,
}

impl ErasedHandler for MethodNotAllowedHandler {
    fn call<'a>(
        &'a self,
        _env: &'a mut forge_web::RequestEnv,
    ) -> Pin<Box<dyn Future<Output = WebResponse> + Send + 'a>> {
        Box::pin(async move {
            let mut response = WebResponse::from_error(&WebError::MethodNotAllowed);
            let allow = self
                .allowed
                .iter()
                .map(Method::as_str)
                .collect::<Vec<_>>()
                .join(", ");
            if let Ok(value) = http::HeaderValue::from_str(&allow) {
                response.headers.insert(http::header::ALLOW, value);
            }
            response
        })
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use forge_kernel::di::ContainerBuilder;
    use forge_web::{HandlerFn, Json, Path, ProbeGate, Router};
    use std::time::Duration;

    #[tokio::test]
    async fn serve_with_probes_clears_ready_on_shutdown() {
        let router = Router::new().get(
            "/ping",
            HandlerFn::new(|| async { forge_web::Json(serde_json::json!({ "ok": true })) }),
        );
        let container = ContainerBuilder::new().build().unwrap();
        let state = ForgeAxumState::new(container, router);
        let probes = ProbeGate::new();
        assert!(!probes.is_ready());

        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let gate = probes.clone();
        let serve = tokio::spawn(async move {
            let policy = ShutdownPolicy::default();
            if policy.mark_ready_on_start {
                gate.set_ready(true);
            }
            let gate2 = gate.clone();
            serve_with_shutdown("127.0.0.1:0".parse().unwrap(), state, async move {
                let _ = rx.await;
                gate2.set_ready(false);
            })
            .await
        });

        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(probes.is_ready());
        let _ = tx.send(());
        let result = tokio::time::timeout(Duration::from_secs(2), serve)
            .await
            .expect("serve timed out")
            .expect("join");
        assert!(result.is_ok());
        assert!(!probes.is_ready());
    }

    #[tokio::test]
    async fn serve_exits_on_shutdown() {
        let router = Router::new().get(
            "/ping",
            HandlerFn::new(|| async { forge_web::Json(serde_json::json!({ "ok": true })) }),
        );
        let container = ContainerBuilder::new().build().unwrap();
        let state = ForgeAxumState::new(container, router);

        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let serve = tokio::spawn(async move {
            serve_with_shutdown("127.0.0.1:0".parse().unwrap(), state, async move {
                let _ = rx.await;
            })
            .await
        });

        tokio::time::sleep(Duration::from_millis(50)).await;
        let _ = tx.send(());
        let result = tokio::time::timeout(Duration::from_secs(2), serve)
            .await
            .expect("serve timed out")
            .expect("join");
        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn slow_body_times_out_with_408() {
        use tower::ServiceExt;

        struct NeverBody;

        impl http_body::Body for NeverBody {
            type Data = bytes::Bytes;
            type Error = std::io::Error;

            fn poll_frame(
                self: std::pin::Pin<&mut Self>,
                _cx: &mut std::task::Context<'_>,
            ) -> std::task::Poll<Option<Result<http_body::Frame<Self::Data>, Self::Error>>>
            {
                std::task::Poll::Pending
            }

            fn is_end_stream(&self) -> bool {
                false
            }

            fn size_hint(&self) -> http_body::SizeHint {
                http_body::SizeHint::default()
            }
        }

        let router = Router::new();
        let container = ContainerBuilder::new().build().unwrap();
        let state =
            ForgeAxumState::new(container, router).body_read_timeout(Duration::from_millis(50));
        let app = build_router(state);
        let req = axum::http::Request::builder()
            .method("POST")
            .uri("/slow")
            .body(Body::new(NeverBody))
            .unwrap();

        let response = tokio::time::timeout(Duration::from_secs(2), app.oneshot(req))
            .await
            .expect("body read must be bounded")
            .expect("infallible");
        assert_eq!(response.status(), http::StatusCode::REQUEST_TIMEOUT);
    }

    #[tokio::test]
    async fn oversized_body_returns_413() {
        use tower::ServiceExt;

        let router = Router::new().post(
            "/echo",
            forge_web::HandlerFnBody::new(
                |forge_web::Json(v): forge_web::Json<serde_json::Value>| async move {
                    forge_web::Json(v)
                },
            ),
        );
        let container = ContainerBuilder::new().build().unwrap();
        let state = ForgeAxumState::new(container, router).max_body_bytes(16);
        let app = build_router(state);

        let req = axum::http::Request::builder()
            .method("POST")
            .uri("/echo")
            .header("content-type", "application/json")
            .body(Body::from(vec![b'x'; 64]))
            .unwrap();

        let response = app.oneshot(req).await.unwrap();
        assert_eq!(response.status(), http::StatusCode::PAYLOAD_TOO_LARGE);
        let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["code"], "payload_too_large");
    }

    #[tokio::test]
    async fn native_wildcard_route_matches_multiple_segments() {
        use tower::ServiceExt;

        let router = Router::new().get(
            "/files/{*path}",
            HandlerFn::new(|Path(path): Path<String>| async move {
                Json(serde_json::json!({ "path": path }))
            }),
        );
        let container = ContainerBuilder::new().build().unwrap();
        let app = build_router(ForgeAxumState::new(container, router));
        let request = axum::http::Request::builder()
            .method("GET")
            .uri("/files/a/b/c.txt")
            .body(Body::empty())
            .unwrap();

        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), http::StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["path"], "a/b/c.txt");
    }
}

/// W3C `traceparent` extraction   parent span + `x-trace-id` echo (feature `otel`).
#[cfg(feature = "otel")]
mod trace {
    use forge_web::{RequestParts, WebResponse};
    use opentelemetry::propagation::Extractor;
    use opentelemetry::trace::TraceContextExt;
    use tracing::Span;
    use tracing_opentelemetry::OpenTelemetrySpanExt;

    pub struct TraceState {
        pub span: Span,
        trace_id: Option<String>,
    }

    struct Carrier<'a>(&'a http::HeaderMap);

    impl Extractor for Carrier<'_> {
        fn get(&self, key: &str) -> Option<&str> {
            self.0.get(key).and_then(|v| v.to_str().ok())
        }

        fn keys(&self) -> Vec<&str> {
            self.0.keys().map(|k| k.as_str()).collect()
        }
    }

    /// Lowercase 32-hex, non-zero trace id from a W3C `traceparent`.
    fn parse_trace_id(value: &str) -> Option<String> {
        let mut parts = value.split('-');
        let version = parts.next()?;
        let trace_id = parts.next()?;
        let span_id = parts.next()?;
        let flags = parts.next()?;
        if version.len() != 2
            || flags.len() != 2
            || trace_id.len() != 32
            || span_id.len() != 16
            || parts.next().is_some()
        {
            return None;
        }
        if !trace_id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            || trace_id.bytes().all(|b| b == b'0')
        {
            return None;
        }
        Some(trace_id.to_string())
    }

    pub fn begin(parts: &RequestParts) -> TraceState {
        // Requires `forge_obs::install_otlp` to have installed the W3C propagator;
        // the default no-op propagator simply yields no parent.
        let parent =
            opentelemetry::global::get_text_map_propagator(|p| p.extract(&Carrier(&parts.headers)));
        let trace_id = parts
            .headers
            .get("traceparent")
            .and_then(|v| v.to_str().ok())
            .and_then(parse_trace_id);
        let span = tracing::info_span!(
            "http.request",
            "http.request.method" = %parts.method,
            "url.path" = %parts.uri.path(),
            "http.response.status_code" = tracing::field::Empty,
        );
        if parent.span().span_context().is_valid() {
            span.set_parent(parent);
        }
        TraceState { span, trace_id }
    }

    pub fn finish(state: &mut TraceState, mut response: WebResponse) -> WebResponse {
        state
            .span
            .record("http.response.status_code", response.status.as_u16() as u64);
        if let Some(id) = &state.trace_id {
            if let Ok(value) = http::HeaderValue::from_str(id) {
                response.headers.insert("x-trace-id", value);
            }
        }
        response
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn parses_strict_w3c_traceparent() {
            let id = "4bf92f3577b34da6a3ce929d0e0e4736";
            assert_eq!(
                parse_trace_id(&format!("00-{id}-00f067aa0ba902b7-01")).as_deref(),
                Some(id)
            );
            assert!(parse_trace_id(&format!("00-{id}-00f067aa0ba902b7")).is_none());
            assert!(
                parse_trace_id(&format!("00-{}-00f067aa0ba902b7-01", id.to_uppercase())).is_none()
            );
            assert!(
                parse_trace_id("00-00000000000000000000000000000000-00f067aa0ba902b7-01").is_none()
            );
            assert!(parse_trace_id("garbage").is_none());
        }
    }
}
