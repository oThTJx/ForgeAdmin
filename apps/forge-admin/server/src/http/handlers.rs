//! Product-level HTTP handlers: health, readiness, metrics, OpenAPI, Swagger UI.

use forge_auth::CurrentUser;
use forge_data_postgres::PgDatabase;
use forge_module_messaging::SharedRealtimeHub;
use forge_web::{
    Headers, Inject, Json, OriginPolicy, Query, ResponseBody, WebError, WebResponse,
    WebSocketConnection, WebSocketFuture, WebSocketHandler, WebSocketMessage, WebSocketUpgrade,
};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

/// Authenticated realtime hub: pushes messaging events for the current user.
struct RealtimeUserHub {
    user_id: String,
    hub: SharedRealtimeHub,
}

impl WebSocketHandler for RealtimeUserHub {
    fn call<'a>(&'a self, mut socket: Box<dyn WebSocketConnection>) -> WebSocketFuture<'a, ()> {
        Box::pin(async move {
            let mut rx = self.hub.subscribe(&self.user_id);
            let hello = json!({
                "type": "realtime.hello",
                "user_id": self.user_id,
            })
            .to_string();
            socket.send(WebSocketMessage::Text(hello)).await?;

            loop {
                tokio::select! {
                    incoming = socket.recv() => {
                        match incoming? {
                            Some(WebSocketMessage::Close) | None => break,
                            Some(other) => {
                                // Keep echo behavior for pings / client keepalives.
                                if !matches!(other, WebSocketMessage::Text(_)) {
                                    socket.send(other).await?;
                                }
                            }
                        }
                    }
                    event = rx.recv() => {
                        match event {
                            Ok(value) => {
                                let body = value.to_string();
                                socket.send(WebSocketMessage::Text(body)).await?;
                            }
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                        }
                    }
                }
            }
            socket.close().await
        })
    }
}

/// `GET /realtime/ws` — Origin policy then WebSocket upgrade (per-user messaging hub).
pub async fn realtime_ws(
    Headers(headers): Headers,
    user: CurrentUser,
    Inject(policy): Inject<Arc<OriginPolicy>>,
    Inject(hub): Inject<SharedRealtimeHub>,
    upgrade: WebSocketUpgrade,
) -> Result<WebResponse, WebError> {
    policy.check(
        headers.get(http::header::ORIGIN),
        headers.get(http::header::HOST),
    )?;
    Ok(upgrade.accept(Arc::new(RealtimeUserHub {
        user_id: user.user.id.clone(),
        hub: (*hub).clone(),
    })))
}

#[derive(Clone)]
pub struct OpenApiDoc(pub serde_json::Value);

#[derive(Clone)]
pub struct DbPing(pub PgDatabase);

/// Readiness dependencies: DB + object store + job queue (Task 34).
#[derive(Clone)]
pub struct ReadyDeps {
    pub db: PgDatabase,
    pub objects: Arc<dyn forge_contracts::storage::ObjectStore>,
    pub queue: Arc<dyn forge_jobs::JobQueue>,
}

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

/// Readiness: 200 when DB, object store, and job queue all answer; 503 otherwise.
pub async fn ready(Inject(deps): Inject<ReadyDeps>) -> WebResponse {
    let db_ok = deps.db.ping().await.is_ok();
    let store_ok = match forge_contracts::storage::ObjectKey::new("forge/ready-probe") {
        Ok(key) => match deps.objects.head(&key).await {
            Ok(_) => true,
            Err(forge_contracts::storage::ObjectStoreError::NotFound(_)) => true,
            Err(_) => false,
        },
        Err(_) => false,
    };
    let queue_ok = deps.queue.stats().await.is_ok();
    let ready = db_ok && store_ok && queue_ok;
    let status = if ready {
        http::StatusCode::OK
    } else {
        http::StatusCode::SERVICE_UNAVAILABLE
    };
    WebResponse::json(
        status,
        &serde_json::json!({
            "ready": ready,
            "checks": {
                "db": db_ok,
                "object_store": store_ok,
                "job_queue": queue_ok,
            }
        }),
    )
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
