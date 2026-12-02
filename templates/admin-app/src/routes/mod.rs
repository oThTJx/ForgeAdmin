//! Explicit route registration surface for the template.

use crate::http::handlers::health;
use forge_web::{HandlerFn, Json, Router, WebError};

/// Register non-CRUD example routes (health).
pub fn mount(router: Router) -> Router {
    router.get(
        "/health",
        HandlerFn::new(|| async move {
            Ok::<_, WebError>(Json(health::status()))
        }),
    )
}
