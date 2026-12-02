//! Minimal API template — Kernel + forge-web only.
//! Smoke: `cargo tree` must not contain Admin, Agent, Jobs, or workflow runtimes.

use forge_web::{HandlerFn, Json, Router, WebError};
use serde_json::json;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let _router = Router::new().get(
        "/health",
        HandlerFn::new(|| async move { Ok::<_, WebError>(Json(json!({ "ok": true }))) }),
    );
    println!("minimal-api ready (no Admin/Agent/Jobs/Workflow deps)");
    Ok(())
}
