use crate::model::{PaymentBindingRecord, PaymentMethodRecord};
use crate::store::PaymentStore;
use crate::{PaymentRuntime, PaymentRuntimeLoader, PaymentRuntimeSnapshot};
use axum::extract::{Path, State};
use axum::http::Method;
use axum::routing::{get, put};
use axum::{Json, Router};
use forge_auth::CurrentUser;
use forge_kernel::core::permissions_grant;
use forge_module_integrations_api::ProviderKey;
use forge_module_payment_api::{
    PaymentBindingId, PaymentMethodId, PaymentMethodView, PaymentScene,
};
use forge_web_axum::{RouteCatalog, RouterContribution, WebError};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

#[derive(Clone)]
pub struct PaymentAdminState {
    pub store: Arc<dyn PaymentStore>,
    pub runtime: Arc<PaymentRuntime>,
    pub loader: Arc<PaymentRuntimeLoader>,
}

fn require(user: &CurrentUser, permission: &str) -> Result<(), WebError> {
    if permissions_grant(user.user.permissions.iter().map(String::as_str), permission)
        || permissions_grant(user.user.permissions.iter().map(String::as_str), "*")
    {
        Ok(())
    } else {
        Err(WebError::Forbidden(format!(
            "missing permission {permission}"
        )))
    }
}

fn tenant(user: &CurrentUser) -> String {
    user.user
        .attrs
        .get("tenant")
        .map(str::to_string)
        .unwrap_or_else(|| "default".into())
}

async fn list_bindings(
    user: CurrentUser,
    State(state): State<PaymentAdminState>,
) -> Result<Json<Value>, WebError> {
    require(&user, "payment.access")?;
    let rows = state
        .store
        .list_bindings(&tenant(&user))
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": rows })))
}

#[derive(Deserialize)]
struct BindingIn {
    public_id: String,
    application_id: String,
    merchant_credential_id: String,
    enabled: Option<bool>,
}

async fn put_binding(
    user: CurrentUser,
    Path(id): Path<String>,
    State(state): State<PaymentAdminState>,
    Json(body): Json<BindingIn>,
) -> Result<Json<Value>, WebError> {
    require(&user, "payment.update")?;
    let binding = PaymentBindingRecord {
        id: PaymentBindingId::parse(id).map_err(|error| WebError::BadRequest(error.to_string()))?,
        public_id: body.public_id,
        tenant_id: tenant(&user),
        application_id: body.application_id,
        merchant_credential_id: body.merchant_credential_id,
        enabled: body.enabled.unwrap_or(false),
    };
    state
        .store
        .upsert_binding(binding.clone())
        .await
        .map_err(WebError::Internal)?;
    let apply = state
        .loader
        .reload(&state.runtime, &binding.tenant_id)
        .await;
    Ok(Json(json!({
        "data": binding,
        "apply_status": apply_status(apply),
    })))
}

async fn list_methods(
    user: CurrentUser,
    State(state): State<PaymentAdminState>,
) -> Result<Json<Value>, WebError> {
    require(&user, "payment.access")?;
    let rows = state
        .store
        .list_methods(&tenant(&user))
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": rows })))
}

#[derive(Deserialize)]
struct MethodIn {
    binding_id: String,
    provider: String,
    scene: String,
    display_name: String,
    allowed_return_urls: Option<Vec<String>>,
    enabled: Option<bool>,
}

async fn put_method(
    user: CurrentUser,
    Path(id): Path<String>,
    State(state): State<PaymentAdminState>,
    Json(body): Json<MethodIn>,
) -> Result<Json<Value>, WebError> {
    require(&user, "payment.update")?;
    let tenant_id = tenant(&user);
    let config_version = state
        .store
        .list_methods(&tenant_id)
        .await
        .map_err(WebError::Internal)?
        .into_iter()
        .find(|existing| existing.id.as_str() == id)
        .map(|existing| existing.config_version.saturating_add(1))
        .unwrap_or(1);
    let method = PaymentMethodRecord {
        id: PaymentMethodId::parse(id).map_err(|error| WebError::BadRequest(error.to_string()))?,
        tenant_id,
        binding_id: PaymentBindingId::parse(body.binding_id)
            .map_err(|error| WebError::BadRequest(error.to_string()))?,
        provider: ProviderKey::parse(body.provider)
            .map_err(|error| WebError::BadRequest(error.to_string()))?,
        scene: PaymentScene::parse(&body.scene)
            .map_err(|error| WebError::BadRequest(error.to_string()))?,
        display_name: body.display_name,
        allowed_return_urls: body.allowed_return_urls.unwrap_or_default(),
        enabled: body.enabled.unwrap_or(false),
        config_version,
    };
    let view = PaymentMethodView {
        id: method.id.clone(),
        tenant_id: method.tenant_id.clone(),
        provider: method.provider.clone(),
        scene: method.scene,
        display_name: method.display_name.clone(),
        allowed_return_urls: method.allowed_return_urls.clone(),
        enabled: method.enabled,
        config_version: method.config_version,
    };
    for url in &view.allowed_return_urls {
        view.allow_return_url(url)
            .map_err(|error| WebError::BadRequest(error.to_string()))?;
    }
    state
        .store
        .upsert_method(method.clone())
        .await
        .map_err(WebError::Internal)?;
    let apply = state.loader.reload(&state.runtime, &method.tenant_id).await;
    Ok(Json(json!({
        "data": method,
        "apply_status": apply_status(apply),
    })))
}

fn apply_status(
    result: Result<PaymentRuntimeSnapshot, forge_module_payment_api::PaymentError>,
) -> Value {
    match result {
        Ok(snapshot) => json!({
            "status": "applied",
            "generation": snapshot.generation,
        }),
        Err(error) => json!({
            "status": "apply_error",
            "code": error.code(),
            "message": error.to_string(),
        }),
    }
}

pub fn protected_routes(state: PaymentAdminState) -> RouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/admin/payment-bindings")
        .route(Method::PUT, "/admin/payment-bindings/{id}")
        .route(Method::GET, "/admin/payment-methods")
        .route(Method::PUT, "/admin/payment-methods/{id}");
    let router = Router::new()
        .route("/admin/payment-bindings", get(list_bindings))
        .route("/admin/payment-bindings/{id}", put(put_binding))
        .route("/admin/payment-methods", get(list_methods))
        .route("/admin/payment-methods/{id}", put(put_method))
        .with_state(state);
    RouterContribution::new(router, catalog)
}
