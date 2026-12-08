//! Product-level HTTP handlers: health, readiness, metrics, OpenAPI, Swagger UI.

use axum::response::{Html, IntoResponse, Response};
use axum::Json;
use forge_data_postgres::PgDatabase;
use forge_web_axum::Metrics;
use serde::Deserialize;
use std::sync::Arc;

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
    pub metrics: Arc<Metrics>,
    /// When set, `/metrics?token=...` must match (scrape config carries it).
    pub token: Option<String>,
}

#[derive(Deserialize)]
pub struct MetricsQuery {
    pub token: Option<String>,
}

pub async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": true, "service": "forge-admin" }))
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

pub async fn docs() -> Response {
    Html(DOCS_HTML).into_response()
}
