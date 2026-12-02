//! Product-level HTTP handlers: health, readiness, metrics, OpenAPI, Swagger UI.

use forge_data_postgres::PgDatabase;
use forge_web::{
    Headers, Inject, Json, OriginPolicy, Query, ResponseBody, WebError, WebResponse,
    WebSocketConnection, WebSocketFuture, WebSocketHandler, WebSocketMessage, WebSocketUpgrade,
};
use serde::Deserialize;
use std::sync::Arc;

/// Authenticated realtime echo WebSocket (cookie/Bearer via AuthSessionMiddleware).
struct RealtimeEcho;

impl WebSocketHandler for RealtimeEcho {
    fn call<'a>(&'a self, mut socket: Box<dyn WebSocketConnection>) -> WebSocketFuture<'a, ()> {
        Box::pin(async move {
            while let Some(msg) = socket.recv().await? {
                match msg {
                    WebSocketMessage::Close => break,
                    other => socket.send(other).await?,
                }
            }
            socket.close().await
        })
    }
}

/// `GET /realtime/ws` — Origin policy then WebSocket upgrade.
pub async fn realtime_ws(
    Headers(headers): Headers,
    Inject(policy): Inject<Arc<OriginPolicy>>,
    upgrade: WebSocketUpgrade,
) -> Result<WebResponse, WebError> {
    policy.check(
        headers.get(http::header::ORIGIN),
        headers.get(http::header::HOST),
    )?;
    Ok(upgrade.accept(Arc::new(RealtimeEcho)))
}

#[derive(Clone)]
pub struct OpenApiDoc(pub serde_json::Value);

#[derive(Clone)]
pub struct DbPing(pub PgDatabase);

#[derive(Clone)]
pub struct MetricsDoc {
    pub metrics: Arc<forge_web::Metrics>,
    /// When set, `/metrics?token=...` must match (scrape config carries it).
    pub token: Option<String>,
}

#[derive(Deserialize)]
pub struct MetricsQuery {
    token: Option<String>,
}

/// Prometheus text exposition (version 0.0.4).
pub async fn metrics(
    Inject(doc): Inject<MetricsDoc>,
    Query(query): Query<MetricsQuery>,
) -> Result<WebResponse, WebError> {
    if let Some(expected) = &doc.token {
        if query.token.as_deref() != Some(expected.as_str()) {
            return Err(WebError::Unauthorized("metrics token required".into()));
        }
    }
    let mut headers = http::HeaderMap::new();
    headers.insert(
        http::header::CONTENT_TYPE,
        http::HeaderValue::from_static("text/plain; version=0.0.4; charset=utf-8"),
    );
    Ok(WebResponse {
        status: http::StatusCode::OK,
        headers,
        body: ResponseBody::Bytes(bytes::Bytes::from(doc.metrics.render())),
    })
}

pub async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": true, "service": "forge-admin" }))
}

/// Readiness: 200 when the database answers, 503 otherwise.
pub async fn ready(Inject(ping): Inject<DbPing>) -> WebResponse {
    let ok = ping.0.ping().await.is_ok();
    let status = if ok {
        http::StatusCode::OK
    } else {
        http::StatusCode::SERVICE_UNAVAILABLE
    };
    WebResponse::json(status, &serde_json::json!({ "ready": ok }))
        .unwrap_or_else(|_| WebResponse::new(status))
}

pub async fn openapi(Inject(doc): Inject<OpenApiDoc>) -> Json<serde_json::Value> {
    Json(doc.0.clone())
}

const DOCS_HTML: &str = r##"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>Forge Admin API</title>
  <link rel="stylesheet" href="https://unpkg.com/swagger-ui-dist@5/swagger-ui.css" />
</head>
<body>
  <div id="swagger-ui"></div>
  <script src="https://unpkg.com/swagger-ui-dist@5/swagger-ui-bundle.js"></script>
  <script>
    window.ui = SwaggerUIBundle({ url: "/openapi.json", dom_id: "#swagger-ui" });
  </script>
</body>
</html>"##;

pub async fn docs() -> WebResponse {
    let mut headers = http::HeaderMap::new();
    headers.insert(
        http::header::CONTENT_TYPE,
        http::HeaderValue::from_static("text/html; charset=utf-8"),
    );
    WebResponse {
        status: http::StatusCode::OK,
        headers,
        body: ResponseBody::Bytes(bytes::Bytes::from_static(DOCS_HTML.as_bytes())),
    }
}
