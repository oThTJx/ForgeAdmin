use crate::model::{PaymentBindingRecord, PaymentMethodRecord};
use crate::store::PaymentStore;
use crate::{PaymentReconciler, PaymentRuntime, PaymentRuntimeLoader, PaymentRuntimeSnapshot};
use axum::extract::{Path, Query, State};
use axum::http::Method;
use axum::routing::{get, put};
use axum::{Json, Router};
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::CurrentUser;
use forge_jobs::{JobEnvelope, JobQueue};
use forge_kernel::core::permissions_grant;
use forge_module_integrations_api::ProviderKey;
use forge_module_payment_api::{
    PaymentAttemptId, PaymentBindingId, PaymentMethodId, PaymentMethodView, PaymentNotificationId,
    PaymentScene,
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
    pub reconciler: Arc<PaymentReconciler>,
    pub jobs: Arc<dyn JobQueue>,
    pub audit: SharedAudit,
}

impl axum::extract::FromRef<PaymentAdminState> for SharedAudit {
    fn from_ref(state: &PaymentAdminState) -> Self {
        state.audit.clone()
    }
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
    State(audit): State<SharedAudit>,
    Json(body): Json<BindingIn>,
) -> Result<Json<Value>, WebError> {
    require(&user, "payment.update")?;
    let binding_id =
        PaymentBindingId::parse(id).map_err(|error| WebError::BadRequest(error.to_string()))?;
    let tenant_id = tenant(&user);
    let existing = state
        .store
        .get_binding(&tenant_id, &binding_id)
        .await
        .map_err(WebError::Internal)?;
    let before = existing
        .as_ref()
        .map(|binding| {
            serde_json::to_value(binding).map_err(|error| WebError::Internal(error.to_string()))
        })
        .transpose()?;
    let binding = PaymentBindingRecord {
        id: binding_id,
        public_id: body.public_id,
        tenant_id,
        application_id: body.application_id,
        merchant_credential_id: body.merchant_credential_id,
        enabled: body.enabled.unwrap_or(false),
    };
    if let Some(existing) = &existing {
        validate_binding_identity(existing, &binding).map_err(WebError::Conflict)?;
    }
    if !binding.enabled {
        let methods = state
            .store
            .list_methods(&binding.tenant_id)
            .await
            .map_err(WebError::Internal)?;
        if methods
            .iter()
            .any(|method| method.binding_id == binding.id && method.enabled)
        {
            return Err(WebError::Conflict(
                "disable the binding's payment methods before disabling the binding".into(),
            ));
        }
    }
    state
        .loader
        .validate_binding(&binding)
        .await
        .map_err(|error| WebError::BadRequest(error.to_string()))?;
    state
        .store
        .upsert_binding(binding.clone())
        .await
        .map_err(payment_store_error)?;
    let apply = state
        .loader
        .reload(&state.runtime, &binding.tenant_id)
        .await;
    let apply = apply_status(apply);
    let after =
        serde_json::to_value(&binding).map_err(|error| WebError::Internal(error.to_string()))?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "payment.binding",
        Some(binding.id.as_str()),
        "upsert",
        before,
        Some(json!({
            "record": after,
            "apply_status": apply,
        })),
    )
    .await?;
    Ok(Json(json!({
        "data": binding,
        "apply_status": apply,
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
    State(audit): State<SharedAudit>,
    Json(body): Json<MethodIn>,
) -> Result<Json<Value>, WebError> {
    require(&user, "payment.update")?;
    let tenant_id = tenant(&user);
    let method_id =
        PaymentMethodId::parse(id).map_err(|error| WebError::BadRequest(error.to_string()))?;
    let existing = state
        .store
        .get_method(&tenant_id, &method_id)
        .await
        .map_err(WebError::Internal)?;
    let before = existing
        .as_ref()
        .map(|method| {
            serde_json::to_value(method).map_err(|error| WebError::Internal(error.to_string()))
        })
        .transpose()?;
    let config_version = existing
        .as_ref()
        .map(|existing| existing.config_version.saturating_add(1))
        .unwrap_or(1);
    let method = PaymentMethodRecord {
        id: method_id,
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
    if let Some(existing) = &existing {
        validate_method_identity(existing, &method).map_err(WebError::Conflict)?;
    }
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
    let binding = state
        .store
        .get_binding(&method.tenant_id, &method.binding_id)
        .await
        .map_err(WebError::Internal)?
        .ok_or_else(|| WebError::BadRequest("payment binding does not exist".into()))?;
    state
        .loader
        .validate_method(&binding, &method)
        .await
        .map_err(|error| WebError::BadRequest(error.to_string()))?;
    state
        .store
        .upsert_method(method.clone())
        .await
        .map_err(payment_store_error)?;
    let apply = state.loader.reload(&state.runtime, &method.tenant_id).await;
    let apply = apply_status(apply);
    let after =
        serde_json::to_value(&method).map_err(|error| WebError::Internal(error.to_string()))?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "payment.method",
        Some(method.id.as_str()),
        "upsert",
        before,
        Some(json!({
            "record": after,
            "apply_status": apply,
        })),
    )
    .await?;
    Ok(Json(json!({
        "data": method,
        "apply_status": apply,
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

fn payment_store_error(error: String) -> WebError {
    if error.contains("PAYMENT_TENANT_CONFLICT")
        || error.contains("PAYMENT_PUBLIC_ID_CONFLICT")
        || error.contains("PAYMENT_METHOD_SCENE_DUPLICATE")
        || error.contains("PAYMENT_IDEMPOTENCY_CONFLICT")
    {
        WebError::Conflict(error)
    } else {
        WebError::Internal(error)
    }
}

fn validate_binding_identity(
    existing: &PaymentBindingRecord,
    next: &PaymentBindingRecord,
) -> Result<(), String> {
    if existing.tenant_id != next.tenant_id
        || existing.public_id != next.public_id
        || existing.application_id != next.application_id
        || existing.merchant_credential_id != next.merchant_credential_id
    {
        return Err(
            "binding public ID, application, and merchant identity are immutable; create a new binding"
                .into(),
        );
    }
    Ok(())
}

fn validate_method_identity(
    existing: &PaymentMethodRecord,
    next: &PaymentMethodRecord,
) -> Result<(), String> {
    if existing.tenant_id != next.tenant_id
        || existing.binding_id != next.binding_id
        || existing.provider != next.provider
        || existing.scene != next.scene
    {
        return Err(
            "method binding, provider, and scene are immutable; create a new payment method".into(),
        );
    }
    Ok(())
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
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require(&user, "payment.reconcile")?;
    let tenant_id = tenant(&user);
    let attempt_id =
        PaymentAttemptId::parse(id).map_err(|error| WebError::BadRequest(error.to_string()))?;
    let result = state
        .reconciler
        .reconcile(&tenant_id, &attempt_id)
        .await
        .map_err(payment_admin_error)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "payment.attempt",
        Some(attempt_id.as_str()),
        "reconcile",
        None,
        Some(json!({
            "status": result.attempt.status,
            "provider_trade_no": result.provider_trade_no,
            "provider_status": result.provider_status,
        })),
    )
    .await?;
    Ok(Json(json!({
        "data": result.attempt,
        "provider": {
            "status": result.provider_status,
            "trade_state": result.trade_state,
            "provider_trade_no": result.provider_trade_no,
        }
    })))
}

fn payment_admin_error(error: forge_module_payment_api::PaymentError) -> WebError {
    use forge_module_payment_api::PaymentError;
    match error {
        PaymentError::NotFound => WebError::NotFound,
        PaymentError::InvalidRequest(message)
        | PaymentError::UnsupportedScene(message)
        | PaymentError::UnsupportedCapability(message)
        | PaymentError::ProviderRejected(message) => WebError::BadRequest(message),
        PaymentError::Conflict(message)
        | PaymentError::AmountMismatch(message)
        | PaymentError::MerchantMismatch(message)
        | PaymentError::TimeoutUnknown(message) => WebError::Conflict(message),
        PaymentError::Unauthorized(message) => WebError::Unauthorized(message),
        PaymentError::Forbidden(message) => WebError::Forbidden(message),
        PaymentError::ProviderUnavailable(message)
        | PaymentError::PaymentConfigInvalid(message)
        | PaymentError::PaymentConfigUnavailable(message) => WebError::Unavailable(message),
        other => WebError::Internal(other.code().into()),
    }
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

async fn redrive_notification(
    user: CurrentUser,
    Path(id): Path<String>,
    State(state): State<PaymentAdminState>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require(&user, "payment.notification.redrive")?;
    let tenant_id = tenant(&user);
    let notification_id = PaymentNotificationId::parse(id)
        .map_err(|error| WebError::BadRequest(error.to_string()))?;
    let notification = state
        .store
        .get_notification_by_id(&tenant_id, &notification_id)
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    if notification.status != forge_module_payment_api::PaymentNotificationStatus::Applied {
        return Err(WebError::Conflict(
            "only applied notifications can be redriven".into(),
        ));
    }
    let attempt_id = notification
        .attempt_id
        .clone()
        .ok_or_else(|| WebError::Conflict("applied notification has no payment attempt".into()))?;
    let attempt = state
        .store
        .get_attempt(&tenant_id, &attempt_id)
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    let provider_trade_no = attempt
        .provider_trade_no
        .clone()
        .ok_or_else(|| WebError::Conflict("payment attempt has no provider trade number".into()))?;
    let merchant_id = notification
        .sanitized_payload_json
        .get("merchant_id")
        .and_then(Value::as_str)
        .ok_or_else(|| WebError::Conflict("notification has no merchant identity".into()))?;
    let app_id = notification
        .sanitized_payload_json
        .get("app_id")
        .and_then(Value::as_str)
        .ok_or_else(|| WebError::Conflict("notification has no application identity".into()))?;
    let envelope = JobEnvelope::new(
        crate::JOB_PAYMENT_SETTLED,
        json!({
            "tenant_id": &attempt.tenant_id,
            "provider": attempt.provider.as_str(),
            "binding_id": attempt.binding_id.as_str(),
            "event_id": format!("redrive:{}", notification.id),
            "provider_trade_no": provider_trade_no,
            "merchant_id": merchant_id,
            "app_id": app_id,
            "seller_id": Value::Null,
            "attempt_id": attempt.id.as_str(),
            "source": &attempt.source,
            "payable_id": &attempt.payable_id,
            "out_trade_no": &attempt.out_trade_no,
            "amount_minor": attempt.amount_minor,
            "currency": &attempt.currency,
            "trade_state": "REDRIVEN",
        }),
    );
    let options = forge_jobs::EnqueueOptions::new()
        .unique_key(format!("payment:redrive:{}", notification.id));
    state
        .jobs
        .enqueue_with(envelope, options)
        .await
        .map_err(|error| WebError::Unavailable(error.to_string()))?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "payment.notification",
        Some(notification.id.as_str()),
        "redrive",
        None,
        Some(json!({
            "attempt_id": attempt.id.as_str(),
            "provider_event_id": notification.provider_event_id,
        })),
    )
    .await?;
    Ok(Json(json!({ "data": { "status": "enqueued" } })))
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

pub fn protected_route_catalog() -> RouteCatalog {
    RouteCatalog::new()
        .route(Method::GET, "/admin/payment-bindings")
        .route(Method::PUT, "/admin/payment-bindings/{id}")
        .route(Method::GET, "/admin/payment-methods")
        .route(Method::PUT, "/admin/payment-methods/{id}")
        .route(Method::GET, "/admin/payment-attempts")
        .route(Method::GET, "/admin/payment-attempts/{id}")
        .route(Method::POST, "/admin/payment-attempts/{id}/reconcile")
        .route(Method::GET, "/admin/payment-notifications")
        .route(Method::GET, "/admin/payment-notifications/{id}")
        .route(Method::POST, "/admin/payment-notifications/{id}/redrive")
        .route(Method::GET, "/admin/payment-refunds")
}

pub fn protected_routes(state: PaymentAdminState) -> RouterContribution {
    let catalog = protected_route_catalog();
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
        .route(
            "/admin/payment-notifications/{id}/redrive",
            axum::routing::post(redrive_notification),
        )
        .route("/admin/payment-refunds", get(list_refunds))
        .with_state(state);
    RouterContribution::new(router, catalog)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binding(application_id: &str, merchant_id: &str) -> PaymentBindingRecord {
        PaymentBindingRecord {
            id: PaymentBindingId::new("binding_1"),
            public_id: "binding_public_1".into(),
            tenant_id: "acme".into(),
            application_id: application_id.into(),
            merchant_credential_id: merchant_id.into(),
            enabled: true,
        }
    }

    fn method(binding_id: &str, scene: PaymentScene) -> PaymentMethodRecord {
        PaymentMethodRecord {
            id: PaymentMethodId::new("pm_1"),
            tenant_id: "acme".into(),
            binding_id: PaymentBindingId::new(binding_id),
            provider: scene.provider(),
            scene,
            display_name: "Payment".into(),
            allowed_return_urls: Vec::new(),
            enabled: true,
            config_version: 1,
        }
    }

    #[test]
    fn binding_identity_is_immutable_after_creation() {
        let existing = binding("app_1", "merchant_1");
        let changed = binding("app_2", "merchant_1");

        assert!(validate_binding_identity(&existing, &changed).is_err());
    }

    #[test]
    fn method_identity_is_immutable_after_creation() {
        let existing = method("binding_1", PaymentScene::WechatNative);
        let changed = method("binding_2", PaymentScene::WechatNative);

        assert!(validate_method_identity(&existing, &changed).is_err());
    }
}
