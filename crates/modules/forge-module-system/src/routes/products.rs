//! Read-only product catalog for platform console operators.

use super::tenants::require_console_admin;
use axum::extract::State;
use axum::Json;
use forge_auth::CurrentUser;
use forge_web_axum::WebError;
use serde_json::{json, Value};

pub(super) async fn list_products(
    user: CurrentUser,
    State(products): State<crate::product_catalog::SharedProductCatalog>,
) -> Result<Json<Value>, WebError> {
    require_console_admin(&user)?;
    Ok(Json(json!({ "data": products.entries() })))
}
