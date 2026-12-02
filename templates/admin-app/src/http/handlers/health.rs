//! Health probe payload for the template.

use serde_json::{json, Value};

/// Returns `{"status":"ok"}` for smoke checks and `/health`.
pub fn status() -> Value {
    json!({ "status": "ok" })
}
