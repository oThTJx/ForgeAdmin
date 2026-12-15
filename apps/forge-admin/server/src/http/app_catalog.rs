//! `GET /admin/app-catalog` — read-only application / hosted-module catalog (ADR-030 §4).
//!
//! The rows are boot facts: the boot `AppCatalog` (enabled applications), the
//! generated Module registry (compiled descriptors) and the resolved profile
//! (enabled modules). Nothing here installs, enables or disables anything —
//! enabling stays a Profile / Bundle / Cargo feature operation. The route is
//! served in the platform application scope.

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use forge_web_axum::{RouteCatalog, RouterContribution};
use http::Method;
use serde_json::Value;
use std::sync::Arc;

use crate::catalog::AppCatalogView;

/// Immutable catalog resolved at boot (it cannot change while the host runs).
#[derive(Clone)]
pub struct AppCatalogHttpState {
    pub view: Arc<AppCatalogView>,
}

async fn app_catalog(State(state): State<AppCatalogHttpState>) -> Json<Value> {
    Json(state.view.to_wire())
}

/// Protected catalog route; the host maps its prefix to the platform app.
pub fn protected_routes(state: AppCatalogHttpState) -> RouterContribution {
    let catalog = RouteCatalog::new().route(Method::GET, "/admin/app-catalog");
    let router = Router::new()
        .route("/admin/app-catalog", get(app_catalog))
        .with_state(state);
    RouterContribution::new(router, catalog)
}
