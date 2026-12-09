use crate::model::{PaymentBindingRecord, PaymentMethodRecord};
use crate::store::PaymentStore;
use crate::{PaymentRuntime, PaymentRuntimeLoader, PaymentRuntimeSnapshot};
use axum::extract::{Path, Query, State};
use axum::http::Method;
use axum::routing::{get, put};
use axum::{Json, Router};
use forge_auth::CurrentUser;
use forge_kernel::core::permissions_grant;
use forge_module_integrations_api::ProviderKey;
use forge_module_payment_api::{
    PaymentAttemptId, PaymentAttemptStatus, PaymentBindingId, PaymentMethodId, PaymentMethodView,
    PaymentNotificationId, PaymentQuery, PaymentScene,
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
            "verification_state": snapshot.verification_state,
        }),
        Err(error) => json!({
            "status": "apply_error",
            "code": error.code(),
            "message": error.to_string(),
        }),
    }
}

#[derive(Deserialize, Default)]
struct PageQuery {
    #[serde(alias = "_start")]
    start: Option<u64>,
    #[serde(alias = "_limit")]
    limit: Option<u64>,
}

async fn list_attempts(
    user: CurrentUser,
    State(state): State<PaymentAdminState>,
    Query(query): Query<PageQuery>,
) -> Result<Json<Value>, WebError> {
    require(&user, "payment.access")?;
    let (rows, total) = state
        .store
        .list_attempts(
            &tenant(&user),
            query.start.unwrap_or(0),
            query.limit.unwrap_or(50).clamp(1, 200),
        )
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": rows, "total": total })))
}

async fn get_attempt(
    user: CurrentUser,
    Path(id): Path<String>,
    State(state): State<PaymentAdminState>,
) -> Result<Json<Value>, WebError> {
    require(&user, "payment.query")?;
    let id =
        PaymentAttemptId::parse(id).map_err(|error| WebError::BadRequest(error.to_string()))?;
    let row = state
        .store
        .get_attempt(&tenant(&user), &id)
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    Ok(Json(json!({ "data": row })))
}

async fn reconcile_attempt(
    user: CurrentUser,
    Path(id): Path<String>,
    State(state): State<PaymentAdminState>,
) -> Result<Json<Value>, WebError> {
    require(&user, "payment.reconcile")?;
    let tenant_id = tenant(&user);
    let attempt_id =
        PaymentAttemptId::parse(id).map_err(|error| WebError::BadRequest(error.to_string()))?;
    let attempt = state
        .store
        .get_attempt(&tenant_id, &attempt_id)
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    if !matches!(
        attempt.status,
        PaymentAttemptStatus::Unknown | PaymentAttemptStatus::Pending
    ) {
        return Err(WebError::Conflict(
            "only pending or unknown attempts can be reconciled".into(),
        ));
    }
    let snapshot = state
        .runtime
        .current(&tenant_id)
        .await
        .ok_or_else(|| WebError::Unavailable("payment configuration unavailable".into()))?;
    let method = snapshot
        .method(attempt.method_id.as_str())
        .cloned()
        .ok_or(WebError::NotFound)?;
    let result = method
        .adapter
        .query_order(
            &method.context,
            &PaymentQuery {
                out_trade_no: Some(attempt.out_trade_no.clone()),
                provider_trade_no: attempt.provider_trade_no.clone(),
            },
        )
        .await
        .map_err(|error| WebError::Unavailable(error.code().into()))?;
    if result
        .amount_minor
        .is_some_and(|amount| amount != attempt.amount_minor)
        || result
            .currency
            .as_deref()
            .is_some_and(|currency| currency != attempt.currency)
    {
        return Err(WebError::Conflict("provider amount mismatch".into()));
    }
    let updated = if result.status != attempt.status {
        state
            .store
            .transition_attempt(
                &tenant_id,
                &attempt_id,
                attempt.status,
                result.status,
                state
                    .runtime
                    .current(&tenant_id)
                    .await
                    .map(|snapshot| snapshot.generation)
                    .unwrap_or(1),
            )
            .await
            .map_err(WebError::Internal)?
    } else {
        attempt
    };
    Ok(Json(json!({
        "data": updated,
        "provider": {
            "status": result.status,
            "trade_state": result.trade_state,
            "provider_trade_no": result.provider_trade_no,
        }
    })))
}

async fn list_notifications(
    user: CurrentUser,
    State(state): State<PaymentAdminState>,
    Query(query): Query<PageQuery>,
) -> Result<Json<Value>, WebError> {
    require(&user, "payment.access")?;
    let (rows, total) = state
        .store
        .list_notifications(
            &tenant(&user),
            query.start.unwrap_or(0),
            query.limit.unwrap_or(50).clamp(1, 200),
        )
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": rows, "total": total })))
}

async fn get_notification(
    user: CurrentUser,
    Path(id): Path<String>,
    State(state): State<PaymentAdminState>,
) -> Result<Json<Value>, WebError> {
    require(&user, "payment.query")?;
    let id = PaymentNotificationId::parse(id)
        .map_err(|error| WebError::BadRequest(error.to_string()))?;
    let row = state
        .store
        .get_notification_by_id(&tenant(&user), &id)
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    Ok(Json(json!({ "data": row })))
}

async fn list_refunds(
    user: CurrentUser,
    State(state): State<PaymentAdminState>,
    Query(query): Query<PageQuery>,
) -> Result<Json<Value>, WebError> {
    require(&user, "payment.access")?;
    let (rows, total) = state
        .store
        .list_refunds(
            &tenant(&user),
            query.start.unwrap_or(0),
            query.limit.unwrap_or(50).clamp(1, 200),
        )
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": rows, "total": total })))
}

pub fn protected_routes(state: PaymentAdminState) -> RouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/admin/payment-bindings")
        .route(Method::PUT, "/admin/payment-bindings/{id}")
        .route(Method::GET, "/admin/payment-methods")
        .route(Method::PUT, "/admin/payment-methods/{id}")
        .route(Method::GET, "/admin/payment-attempts")
        .route(Method::GET, "/admin/payment-attempts/{id}")
        .route(Method::POST, "/admin/payment-attempts/{id}/reconcile")
        .route(Method::GET, "/admin/payment-notifications")
        .route(Method::GET, "/admin/payment-notifications/{id}")
        .route(Method::GET, "/admin/payment-refunds");
    let router = Router::new()
        .route("/admin/payment-bindings", get(list_bindings))
        .route("/admin/payment-bindings/{id}", put(put_binding))
        .route("/admin/payment-methods", get(list_methods))
        .route("/admin/payment-methods/{id}", put(put_method))
        .route("/admin/payment-attempts", get(list_attempts))
        .route("/admin/payment-attempts/{id}", get(get_attempt))
        .route(
            "/admin/payment-attempts/{id}/reconcile",
            axum::routing::post(reconcile_attempt),
        )
        .route("/admin/payment-notifications", get(list_notifications))
        .route("/admin/payment-notifications/{id}", get(get_notification))
        .route("/admin/payment-refunds", get(list_refunds))
        .with_state(state);
    RouterContribution::new(router, catalog)
}
