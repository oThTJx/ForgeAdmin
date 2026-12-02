//! Application-layout smoke for the admin-app template.

use app::{build, database, http};
use serde_json::json;

#[tokio::test]
async fn build_registers_notes_and_empty_registries() {
    let runtime = build().expect("build");
    let ids: Vec<_> = runtime.resources().map(|r| r.id.clone()).collect();
    assert!(ids.iter().any(|id| id == "notes"), "expected notes resource, got {ids:?}");
    assert!(database::migrations::all().is_empty());
    assert!(database::seeders::all().is_empty());
}

#[tokio::test]
async fn health_returns_ok_json() {
    let body = http::handlers::health::status();
    assert_eq!(body, json!({ "status": "ok" }));
}
