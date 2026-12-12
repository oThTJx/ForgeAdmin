//! Product-level HTTP handlers: health, readiness, metrics, OpenAPI, Swagger UI.

use axum::http::HeaderMap;
use axum::response::{Html, IntoResponse, Response};
use axum::Json;
use forge_data_postgres::PgDatabase;
use forge_web_axum::Metrics;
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
    /// When set, `/metrics` requires `Authorization: Bearer <token>`.
    pub token: Option<String>,
}

/// Read the bearer credential without accepting a query-string token (secrets
/// in URLs leak through proxy and access logs).
pub fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let raw = headers
        .get(http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())?;
    let (scheme, token) = raw.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = token.trim();
    (!token.is_empty()).then_some(token)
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
  <style>body{font:16px/1.5 system-ui,sans-serif;max-width:48rem;margin:4rem auto;padding:0 1rem}code{background:#f3f3f3;padding:.15rem .35rem;border-radius:4px}</style>
</head>
<body>
  <h1>Forge Admin API</h1>
  <p>The OpenAPI document is served at <a href="/openapi.json"><code>/openapi.json</code></a>.</p>
  <p>Import it into your OpenAPI viewer. This page loads no third-party assets so
  the Admin origin keeps a strict Content-Security-Policy.</p>
</body>
</html>"##;

pub async fn docs() -> Response {
    Html(DOCS_HTML).into_response()
}
