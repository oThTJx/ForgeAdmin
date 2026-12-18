use crate::config_scope::PaymentConfigScope;
use crate::model::{
    PaymentAttemptRecord, PaymentBindingRecord, PaymentMethodRecord, PaymentRefundRecord,
};
use crate::store::PaymentStore;
use crate::{
    PaymentClock, PaymentReconciler, PaymentRuntime, PaymentRuntimeLoader, PaymentRuntimeSnapshot,
};
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::{has_permission, CurrentUser};
use forge_jobs::{JobEnvelope, JobQueue};
use forge_module_integrations_api::ProviderKey;
use forge_module_payment_api::{
    CreateRefundInput, PaymentAttemptId, PaymentBindingId, PaymentMethodId, PaymentMethodView,
    PaymentNotificationId, PaymentOperatorService, PaymentRefundId, PaymentScene,
};
use forge_web_axum::{RouteCatalog, RouterContribution, WebError};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use time::format_description::well_known::{Iso8601, Rfc3339};
use time::{Date, OffsetDateTime};

#[derive(Clone)]
pub struct PaymentAdminState {
    pub store: Arc<dyn PaymentStore>,
    pub runtime: Arc<PaymentRuntime>,
    pub loader: Arc<PaymentRuntimeLoader>,
    pub reconciler: Arc<PaymentReconciler>,
    pub jobs: Arc<dyn JobQueue>,
    pub operator: Arc<dyn PaymentOperatorService>,
    pub audit: SharedAudit,
    pub clock: Arc<dyn PaymentClock>,
    pub tenant_scoped: bool,
}

impl axum::extract::FromRef<PaymentAdminState> for SharedAudit {
    fn from_ref(state: &PaymentAdminState) -> Self {
        state.audit.clone()
    }
}


/// Explicit scope guard for three-layer config writes/reads. An explicit value
/// must match the actor's session shell (deployment → control/Global; tenant →
/// tenant_base binding; tenant_product → product shell pinned to the trusted
/// `user.tenant_product_id()`). There is no cross-scope fallback.
fn validate_requested_scope(user: &CurrentUser, requested: Option<&str>) -> Result<(), WebError> {
    let Some(raw) = requested else {
        return Err(WebError::BadRequest("data_scope_required".into()));
    };
    match raw {
        "deployment" => {
            if !matches!(user.tenant, forge_auth::TenantBinding::Global) {
                return Err(WebError::Forbidden("data_scope_forbidden".into()));
            }
            Ok(())
        }
        "tenant" => {
            if matches!(user.tenant, forge_auth::TenantBinding::Global) {
                return Err(WebError::Forbidden("data_scope_forbidden".into()));
            }
            if user.product_id.is_some() {
                return Err(WebError::Forbidden("data_scope_forbidden".into()));
            }
            Ok(())
        }
        "tenant_product" => {
            if matches!(user.tenant, forge_auth::TenantBinding::Global) {
                return Err(WebError::Forbidden("data_scope_forbidden".into()));
            }
            if user.product_id.is_none() {
                return Err(WebError::Forbidden(
                    "tenant_product_requires_product_shell".into(),
                ));
            }
            if user
                .tenant_product_id()
                .map(str::trim)
                .is_none_or(str::is_empty)
            {
                return Err(WebError::Forbidden("tenant_product_required".into()));
            }
            Ok(())
        }
        _ => Err(WebError::BadRequest("invalid_data_scope".into())),
    }
}

fn session_tenant_product(user: &CurrentUser) -> Result<(String, String), WebError> {
    let forge_auth::TenantBinding::Tenant { tenant_id } = &user.tenant else {
        return Err(WebError::Forbidden("data_scope_forbidden".into()));
    };
    let tenant_id = forge_kernel::core::validate_tenant_id(tenant_id)
        .map_err(|_| WebError::Forbidden("tenant_invalid".into()))?;
    if user.product_id.is_none() {
        return Err(WebError::Forbidden(
            "tenant_product_requires_product_shell".into(),
        ));
    }
    let tenant_product_id = user
        .tenant_product_id()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .ok_or_else(|| WebError::Forbidden("tenant_product_required".into()))?;
    Ok((tenant_id.to_string(), tenant_product_id.to_string()))
}

/// Resolve the exact config scope for a payment admin request.
///
/// Without an explicit `data_scope`, the session shell decides: product shells
/// resolve to their pinned tenant_product instance; other sessions keep the
/// legacy deployment/tenant resolution. An explicit scope is validated against
/// the session shell and pinned exactly.
fn resolve_config_scope(
    user: &CurrentUser,
    requested: Option<&str>,
    tenant_scoped: bool,
) -> Result<PaymentConfigScope, WebError> {
    if let Some(raw) = requested {
        validate_requested_scope(user, Some(raw))?;
        return match raw {
            "deployment" => Ok(PaymentConfigScope::Deployment),
            "tenant" => {
                let tenant_id = tenant(user, tenant_scoped)?;
                PaymentConfigScope::tenant(tenant_id)
                    .map_err(|_| WebError::Forbidden("tenant_invalid".into()))
            }
            "tenant_product" => {
                let (tenant_id, tenant_product_id) = session_tenant_product(user)?;
                PaymentConfigScope::tenant_product(tenant_id, tenant_product_id)
                    .map_err(|_| WebError::Forbidden("tenant_product_invalid".into()))
            }
            _ => Err(WebError::BadRequest("invalid_data_scope".into())),
        };
    }
    if user.product_id.is_some() {
        let (tenant_id, tenant_product_id) = session_tenant_product(user)?;
        return PaymentConfigScope::tenant_product(tenant_id, tenant_product_id)
            .map_err(|_| WebError::Forbidden("tenant_product_invalid".into()));
    }
    let tenant_id = tenant(user, tenant_scoped)?;
    if tenant_id.is_empty() {
        Ok(PaymentConfigScope::Deployment)
    } else {
        PaymentConfigScope::tenant(tenant_id)
            .map_err(|_| WebError::Forbidden("tenant_invalid".into()))
    }
}

fn require(user: &CurrentUser, permission: &str) -> Result<(), WebError> {
    if has_permission(user, permission) {
        Ok(())
    } else {
        Err(WebError::Forbidden(format!(
            "missing permission {permission}"
        )))
    }
}

fn tenant(user: &CurrentUser, tenant_scoped: bool) -> Result<String, WebError> {
    if matches!(user.tenant, forge_auth::TenantBinding::Global) {
        return match forge_kernel::core::attrs_tenant_context(&user.user.attrs) {
            Some(context) => forge_kernel::core::validate_tenant_id(context)
                .map_err(|_| WebError::Forbidden("tenant_invalid".into())),
            None => Ok(String::new()),
        };
    }
    if has_permission(user, "*") {
        return match forge_kernel::core::attrs_tenant_context(&user.user.attrs) {
            Some(context) => forge_kernel::core::validate_tenant_id(context)
                .map_err(|_| WebError::Forbidden("tenant_invalid".into())),
            None => Ok(forge_kernel::core::SINGLE_TENANT_ID.into()),
        };
    }
    match forge_kernel::core::attrs_tenant(&user.user.attrs) {
        Some(tenant) => forge_kernel::core::validate_tenant_id(tenant)
            .map_err(|_| WebError::Forbidden("tenant_invalid".into())),
        None if tenant_scoped => Err(WebError::Forbidden("tenant_required".into())),
        None => Ok(forge_kernel::core::SINGLE_TENANT_ID.into()),
    }
}


fn scoped_value<T: serde::Serialize>(
    record: &T,
    scope: &PaymentConfigScope,
) -> Result<Value, WebError> {
    let mut value =
        serde_json::to_value(record).map_err(|error| WebError::Internal(error.to_string()))?;
    if let Some(obj) = value.as_object_mut() {
        obj.insert("data_scope".into(), json!(scope.as_str()));
        obj.insert(
            "tenant_id".into(),
            match scope.tenant_id() {
                Some(tenant) => json!(tenant),
                None => Value::Null,
            },
        );
        obj.insert(
            "tenant_product_id".into(),
            match scope.tenant_product_id() {
                Some(tenant_product) => json!(tenant_product),
                None => Value::Null,
            },
        );
    }
    Ok(value)
}

fn scoped_values<T: serde::Serialize>(
    rows: &[T],
    scope: &PaymentConfigScope,
) -> Result<Vec<Value>, WebError> {
    rows.iter().map(|row| scoped_value(row, scope)).collect()
}

fn serialize_before<T: serde::Serialize>(
    record: Option<&T>,
    scope: &PaymentConfigScope,
) -> Result<Option<Value>, WebError> {
    record
        .map(|record| scoped_value(record, scope))
        .transpose()
}

async fn apply_and_audit<T: serde::Serialize>(
    state: &PaymentAdminState,
    audit: &SharedAudit,
    user: &CurrentUser,
    resource: &str,
    scope: &PaymentConfigScope,
    id: &str,
    before: Option<Value>,
    record: &T,
) -> Result<Value, WebError> {
    let apply = apply_status(
        state
            .loader
            .reload_scope(
                &state.runtime,
                scope.tenant_id().unwrap_or(""),
                scope.tenant_product_id().map(str::to_string),
            )
            .await,
    );
    let after = scoped_value(record, scope)?;
    append_audit(
        audit.as_ref(),
        Some(&user.user.id),
        resource,
        Some(id),
        "upsert",
        before,
        Some(json!({
            "record": after,
            "apply_status": apply.clone(),
        })),
    )
    .await?;
    Ok(apply)
}

#[derive(Deserialize, Default)]
struct ScopeQuery {
    #[serde(default)]
    data_scope: Option<String>,
}

async fn list_bindings(
    user: CurrentUser,
    State(state): State<PaymentAdminState>,
    Query(query): Query<ScopeQuery>,
) -> Result<Json<Value>, WebError> {
    require(&user, "payment.access")?;
    let scope = resolve_config_scope(&user, query.data_scope.as_deref(), state.tenant_scoped)?;
    let rows = state
        .store
        .list_bindings(&scope)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({
        "data": scoped_values(&rows, &scope)?,
        "data_scope": scope.as_str(),
        "tenant_id": scope.tenant_id(),
        "tenant_product_id": scope.tenant_product_id(),
    })))
}

#[derive(Deserialize)]
struct BindingIn {
    #[serde(default)]
    data_scope: Option<String>,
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
    let scope = resolve_config_scope(&user, body.data_scope.as_deref(), state.tenant_scoped)?;
    let binding_id =
        PaymentBindingId::parse(id).map_err(|error| WebError::BadRequest(error.to_string()))?;
    let existing = state
        .store
        .get_binding(&scope, &binding_id)
        .await
        .map_err(WebError::Internal)?;
    let before = serialize_before(existing.as_ref(), &scope)?;
    let binding = PaymentBindingRecord {
        id: binding_id,
        public_id: body.public_id,
        tenant_id: scope.record_tenant_id().to_string(),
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
            .list_methods(&scope)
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
        .upsert_binding(&scope, binding.clone())
        .await
        .map_err(payment_store_error)?;
    let apply = apply_and_audit(
        &state,
        &audit,
        &user,
        "payment.binding",
        &scope,
        binding.id.as_str(),
        before,
        &binding,
    )
    .await?;
    Ok(Json(json!({
        "data": scoped_value(&binding, &scope)?,
        "data_scope": scope.as_str(),
        "tenant_id": scope.tenant_id(),
        "tenant_product_id": scope.tenant_product_id(),
        "apply_status": apply,
    })))
}

async fn list_methods(
    user: CurrentUser,
    State(state): State<PaymentAdminState>,
    Query(query): Query<ScopeQuery>,
) -> Result<Json<Value>, WebError> {
    require(&user, "payment.access")?;
    let scope = resolve_config_scope(&user, query.data_scope.as_deref(), state.tenant_scoped)?;
    let rows = state
        .store
        .list_methods(&scope)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({
        "data": scoped_values(&rows, &scope)?,
        "data_scope": scope.as_str(),
        "tenant_id": scope.tenant_id(),
        "tenant_product_id": scope.tenant_product_id(),
    })))
}

#[derive(Deserialize)]
struct MethodIn {
    #[serde(default)]
    data_scope: Option<String>,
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
    let scope = resolve_config_scope(&user, body.data_scope.as_deref(), state.tenant_scoped)?;
    let method_id =
        PaymentMethodId::parse(id).map_err(|error| WebError::BadRequest(error.to_string()))?;
    let existing = state
        .store
        .get_method(&scope, &method_id)
        .await
        .map_err(WebError::Internal)?;
    let before = serialize_before(existing.as_ref(), &scope)?;
    let config_version = existing
        .as_ref()
        .map(|existing| existing.config_version.saturating_add(1))
        .unwrap_or(1);
    let method = PaymentMethodRecord {
        id: method_id,
        tenant_id: scope.record_tenant_id().to_string(),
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
        .get_binding(&scope, &method.binding_id)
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
        .upsert_method(&scope, method.clone())
        .await
        .map_err(payment_store_error)?;
    let apply = apply_and_audit(
        &state,
        &audit,
        &user,
        "payment.method",
        &scope,
        method.id.as_str(),
        before,
        &method,
    )
    .await?;
    Ok(Json(json!({
        "data": scoped_value(&method, &scope)?,
        "data_scope": scope.as_str(),
        "tenant_id": scope.tenant_id(),
        "tenant_product_id": scope.tenant_product_id(),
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
    #[serde(default, rename = "pagination[page]")]
    page: Option<u64>,
    #[serde(default, rename = "pagination[pageSize]")]
    page_size: Option<u64>,
}

impl PageQuery {
    fn offset(&self) -> u64 {
        self.page.unwrap_or(1).saturating_sub(1) * self.limit()
    }

    fn limit(&self) -> u64 {
        self.page_size.unwrap_or(50).clamp(1, 200)
    }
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
            &tenant(&user, state.tenant_scoped)?,
            query.offset(),
            query.limit(),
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
    let detail = state
        .operator
        .attempt_detail(&tenant(&user, state.tenant_scoped)?, &id)
        .await
        .map_err(payment_admin_error)?;
    Ok(Json(json!({ "data": detail })))
}

#[derive(Deserialize)]
struct OperatorRefundIn {
    amount_minor: i64,
    idempotency_key: String,
    reason: Option<String>,
}

async fn create_operator_refund(
    user: CurrentUser,
    Path(id): Path<String>,
    State(state): State<PaymentAdminState>,
    State(audit): State<SharedAudit>,
    Json(body): Json<OperatorRefundIn>,
) -> Result<Json<Value>, WebError> {
    require(&user, "payment.refund")?;
    let attempt_id =
        PaymentAttemptId::parse(id).map_err(|error| WebError::BadRequest(error.to_string()))?;
    let idempotency_key = body.idempotency_key.clone();
    let reason = body.reason.clone();
    let outcome = state
        .operator
        .refund_as_operator(
            &tenant(&user, state.tenant_scoped)?,
            CreateRefundInput {
                attempt_id: attempt_id.clone(),
                amount_minor: body.amount_minor,
                idempotency_key: body.idempotency_key,
                reason: body.reason,
            },
        )
        .await
        .map_err(payment_admin_error)?;
    let detail = outcome.refund;
    if !outcome.replayed {
        append_audit(
            &*audit,
            Some(&user.user.id),
            "payment.refund",
            Some(detail.id.as_str()),
            "payment.refund.operator",
            None,
            Some(json!({
                "attempt_id": attempt_id.as_str(),
                "amount_minor": detail.amount_minor,
                "idempotency_key": idempotency_key,
                "reason": reason,
            })),
        )
        .await?;
    }
    Ok(Json(json!({ "data": detail })))
}

async fn get_refund(
    user: CurrentUser,
    Path(id): Path<String>,
    State(state): State<PaymentAdminState>,
) -> Result<Json<Value>, WebError> {
    require(&user, "payment.query")?;
    let id = PaymentRefundId::parse(id).map_err(|error| WebError::BadRequest(error.to_string()))?;
    let detail = state
        .operator
        .refund_detail(&tenant(&user, state.tenant_scoped)?, &id)
        .await
        .map_err(payment_admin_error)?;
    Ok(Json(json!({ "data": detail })))
}

async fn reconcile_attempt(
    user: CurrentUser,
    Path(id): Path<String>,
    State(state): State<PaymentAdminState>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require(&user, "payment.reconcile")?;
    let tenant_id = tenant(&user, state.tenant_scoped)?;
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
        PaymentError::NotFound | PaymentError::OrderNotFound(_) => WebError::NotFound,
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
        PaymentError::RateLimited(message) => WebError::TooManyRequests(message),
        PaymentError::Unavailable(message)
        | PaymentError::ProviderUnavailable(message)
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
            &tenant(&user, state.tenant_scoped)?,
            query.offset(),
            query.limit(),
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
        .get_notification_by_id(&tenant(&user, state.tenant_scoped)?, &id)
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
    let tenant_id = tenant(&user, state.tenant_scoped)?;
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
        crate::tenant_scope(&attempt.tenant_id)
            .map_err(|error| WebError::Internal(error.to_string()))?,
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
            &tenant(&user, state.tenant_scoped)?,
            query.offset(),
            query.limit(),
        )
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": rows, "total": total })))
}

async fn payment_health(
    user: CurrentUser,
    State(state): State<PaymentAdminState>,
) -> Result<Json<Value>, WebError> {
    require(&user, "payment.access")?;
    let now = state.clock.now_unix();
    let health = state
        .store
        .payment_health(&tenant(&user, state.tenant_scoped)?, now)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": health })))
}

#[derive(Deserialize)]
struct ReportQuery {
    from: String,
    to: String,
}

fn parse_report_range(from: &str, to: &str) -> Result<(u64, u64), WebError> {
    let from_date = Date::parse(from, &Iso8601::DATE)
        .map_err(|_| WebError::BadRequest("from must be YYYY-MM-DD".into()))?;
    let to_date = Date::parse(to, &Iso8601::DATE)
        .map_err(|_| WebError::BadRequest("to must be YYYY-MM-DD".into()))?;
    if from_date > to_date {
        return Err(WebError::BadRequest("from must not be after to".into()));
    }
    if (to_date - from_date).whole_days() > 31 {
        return Err(WebError::BadRequest(
            "report range must not exceed 31 days".into(),
        ));
    }
    let from_unix = from_date.midnight().assume_utc().unix_timestamp() as u64;
    let to_exclusive = to_date
        .next_day()
        .ok_or_else(|| WebError::BadRequest("to is out of range".into()))?;
    let to_unix = to_exclusive.midnight().assume_utc().unix_timestamp() as u64;
    Ok((from_unix, to_unix))
}

fn rfc3339_utc(unix: u64) -> String {
    OffsetDateTime::from_unix_timestamp(unix as i64)
        .ok()
        .and_then(|dt| dt.format(&Rfc3339).ok())
        .unwrap_or_default()
}

fn csv_escape(value: &str) -> String {
    if value.contains(',') || value.contains('"') || value.contains('\n') {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

fn render_payment_report_csv(
    attempts: &[PaymentAttemptRecord],
    refunds: &[PaymentRefundRecord],
) -> String {
    const HEADER: &str = "kind,id,attempt_id,tenant_id,provider,scene,binding_id,out_trade_no,provider_trade_no,amount_minor,currency,status,created_at,paid_at,updated_at";
    let mut lines = Vec::with_capacity(1 + attempts.len() + refunds.len());
    lines.push(HEADER.to_string());
    for attempt in attempts {
        lines.push(format!(
            "attempt,{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
            csv_escape(attempt.id.as_str()),
            "",
            csv_escape(&attempt.tenant_id),
            csv_escape(attempt.provider.as_str()),
            csv_escape(attempt.scene.as_str()),
            csv_escape(attempt.binding_id.as_str()),
            csv_escape(&attempt.out_trade_no),
            csv_escape(attempt.provider_trade_no.as_deref().unwrap_or("")),
            attempt.amount_minor,
            csv_escape(&attempt.currency),
            csv_escape(attempt.status.as_str()),
            csv_escape(&rfc3339_utc(attempt.created_at_unix)),
            csv_escape(&attempt.paid_at_unix.map(rfc3339_utc).unwrap_or_default()),
            csv_escape(&rfc3339_utc(attempt.updated_at_unix)),
        ));
    }
    for refund in refunds {
        lines.push(format!(
            "refund,{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
            csv_escape(refund.id.as_str()),
            csv_escape(refund.attempt_id.as_str()),
            csv_escape(&refund.tenant_id),
            "",
            "",
            "",
            csv_escape(&refund.out_refund_no),
            csv_escape(refund.provider_refund_id.as_deref().unwrap_or("")),
            refund.amount_minor,
            csv_escape(&refund.currency),
            csv_escape(refund.status.as_str()),
            csv_escape(&rfc3339_utc(refund.created_at_unix)),
            "",
            csv_escape(&rfc3339_utc(refund.updated_at_unix)),
        ));
    }
    lines.join("\n")
}

async fn payment_report(
    user: CurrentUser,
    State(state): State<PaymentAdminState>,
    Query(query): Query<ReportQuery>,
) -> Result<impl IntoResponse, WebError> {
    require(&user, "payment.access")?;
    let (from_unix, to_unix) = parse_report_range(&query.from, &query.to)?;
    let tenant_id = tenant(&user, state.tenant_scoped)?;
    let attempts = state
        .store
        .list_attempts_between(&tenant_id, from_unix, to_unix, 100_000)
        .await
        .map_err(WebError::Internal)?;
    let refunds = state
        .store
        .list_refunds_between(&tenant_id, from_unix, to_unix, 100_000)
        .await
        .map_err(WebError::Internal)?;
    let csv = render_payment_report_csv(&attempts, &refunds);
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"payment-report.csv\""),
    );
    Ok((StatusCode::OK, headers, csv))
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
        .route(Method::POST, "/admin/payment-attempts/{id}/refunds")
        .route(Method::GET, "/admin/payment-notifications")
        .route(Method::GET, "/admin/payment-notifications/{id}")
        .route(Method::POST, "/admin/payment-notifications/{id}/redrive")
        .route(Method::GET, "/admin/payment-refunds")
        .route(Method::GET, "/admin/payment-refunds/{id}")
        .route(Method::GET, "/admin/payment-health")
        .route(Method::GET, "/admin/payment-report")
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
            post(reconcile_attempt),
        )
        .route(
            "/admin/payment-attempts/{id}/refunds",
            post(create_operator_refund),
        )
        .route("/admin/payment-notifications", get(list_notifications))
        .route("/admin/payment-notifications/{id}", get(get_notification))
        .route(
            "/admin/payment-notifications/{id}/redrive",
            post(redrive_notification),
        )
        .route("/admin/payment-refunds", get(list_refunds))
        .route("/admin/payment-refunds/{id}", get(get_refund))
        .route("/admin/payment-health", get(payment_health))
        .route("/admin/payment-report", get(payment_report))
        .with_state(state);
    RouterContribution::new(router, catalog)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MemoryPaymentStore, PaymentReconciler, PaymentRuntimeLoader};
    use forge_admin_runtime::{AuditSink, MemoryAuditLog};
    use forge_auth::{CurrentUser, UserAccount, UserStatus};
    use forge_jobs::MemoryJobQueue;
    use forge_kernel::core::{AttrMap, Identity};
    use forge_module_integrations_api::{
        ApplicationId, IntegrationApplication, IntegrationCatalog, IntegrationFuture,
        IntegrationSnapshot,
    };
    use forge_module_payment_api::{
        CreateRefundInput, OperatorRefundOutcome, PaymentAttemptDetail, PaymentFuture,
        PaymentOperatorService, PaymentProviderFactoryRegistry, PaymentRefundDetail,
        PaymentRefundId, PaymentRefundStatus, PaymentScene,
    };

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

    struct Catalog;
    impl IntegrationCatalog for Catalog {
        fn load_snapshot<'a>(
            &'a self,
            _scope: forge_module_integrations_api::IntegrationScope,
        ) -> IntegrationFuture<'a, IntegrationSnapshot> {
            Box::pin(async { Ok(IntegrationSnapshot::default()) })
        }

        fn load_application<'a>(
            &'a self,
            _id: &'a ApplicationId,
        ) -> IntegrationFuture<'a, Option<IntegrationApplication>> {
            Box::pin(async { Ok(None) })
        }
    }

    struct StubOperator {
        refund_tenant: String,
        replayed: bool,
    }

    impl PaymentOperatorService for StubOperator {
        fn attempt_detail<'a>(
            &'a self,
            _tenant_id: &'a str,
            _attempt_id: &'a PaymentAttemptId,
        ) -> PaymentFuture<'a, PaymentAttemptDetail> {
            Box::pin(async { Err(forge_module_payment_api::PaymentError::NotFound) })
        }

        fn refund_as_operator<'a>(
            &'a self,
            tenant_id: &'a str,
            input: CreateRefundInput,
        ) -> PaymentFuture<'a, OperatorRefundOutcome> {
            let expected = self.refund_tenant.clone();
            Box::pin(async move {
                if tenant_id != expected {
                    return Err(forge_module_payment_api::PaymentError::NotFound);
                }
                Ok(OperatorRefundOutcome {
                    refund: PaymentRefundDetail {
                        id: PaymentRefundId::new("refund_op_1"),
                        attempt_id: input.attempt_id,
                        out_refund_no: "refund_trade_1".into(),
                        provider_refund_id: None,
                        status: PaymentRefundStatus::Pending,
                        amount_minor: input.amount_minor,
                        currency: "CNY".into(),
                        failure_code: None,
                        failure_message: None,
                        created_at_unix: 1,
                        updated_at_unix: 1,
                    },
                    replayed: self.replayed,
                })
            })
        }

        fn refund_detail<'a>(
            &'a self,
            _tenant_id: &'a str,
            _refund_id: &'a PaymentRefundId,
        ) -> PaymentFuture<'a, PaymentRefundDetail> {
            Box::pin(async { Err(forge_module_payment_api::PaymentError::NotFound) })
        }

        fn refund_late_capture<'a>(
            &'a self,
            _tenant_id: &'a str,
            _input: CreateRefundInput,
        ) -> PaymentFuture<'a, OperatorRefundOutcome> {
            Box::pin(async { Err(forge_module_payment_api::PaymentError::NotFound) })
        }
    }

    fn user_with(perms: &[&str], tenant: Option<&str>) -> CurrentUser {
        let mut attrs = AttrMap::new();
        if let Some(tenant) = tenant {
            attrs.insert("tenant", tenant);
        }
        CurrentUser {
            session_id: "s1".into(),
            user: UserAccount {
                id: "u1".into(),
                username: "admin".into(),
                password: String::new(),
                status: UserStatus::Active,
                permissions: perms.iter().map(|s| (*s).to_string()).collect(),
                perm_version: 1,
                deleted: false,
                attrs,
                allowed_entries: vec![],
                locale: "en-US".into(),

                is_super_admin: false,
            },
            identity: Identity {
                user_id: Some("u1".into()),
                entry: None,
                attrs: AttrMap::new(),
                perm_version: 1,
            },

            tenant: match tenant {
                Some(tenant) => forge_auth::TenantBinding::tenant(tenant),
                None => forge_auth::TenantBinding::single_default(),
            },
        product_id: None,
            effective_permissions: None,
        }
    }

    fn product_user_with(
        perms: &[&str],
        tenant: &str,
        product_id: &str,
        tenant_product_id: Option<&str>,
    ) -> CurrentUser {
        let mut user = user_with(perms, Some(tenant));
        user.product_id = Some(product_id.into());
        if let Some(tenant_product_id) = tenant_product_id {
            user.identity
                .attrs
                .insert("tenant_product_id", tenant_product_id);
            user.user
                .attrs
                .insert("tenant_product_id", tenant_product_id);
        }
        user
    }

    fn global_user_with(perms: &[&str]) -> CurrentUser {
        let mut user = user_with(perms, None);
        user.tenant = forge_auth::TenantBinding::Global;
        user
    }

    fn admin_state(
        operator: Arc<dyn PaymentOperatorService>,
        audit: SharedAudit,
    ) -> PaymentAdminState {
        admin_state_with_store(Arc::new(MemoryPaymentStore::new()), operator, audit)
    }

    fn admin_state_with_store(
        store: Arc<dyn PaymentStore>,
        operator: Arc<dyn PaymentOperatorService>,
        audit: SharedAudit,
    ) -> PaymentAdminState {
        let runtime = Arc::new(PaymentRuntime::empty());
        PaymentAdminState {
            store: store.clone(),
            runtime: runtime.clone(),
            loader: Arc::new(PaymentRuntimeLoader::new(
                store.clone(),
                Arc::new(Catalog),
                Arc::new(PaymentProviderFactoryRegistry::new(Vec::new()).unwrap()),
            )),
            reconciler: Arc::new(PaymentReconciler::new(store, runtime)),
            jobs: Arc::new(MemoryJobQueue::new()),
            operator,
            audit,
            clock: Arc::new(crate::SystemPaymentClock),
            tenant_scoped: false,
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

    #[tokio::test]
    async fn operator_refund_requires_payment_refund_permission() {
        let audit = MemoryAuditLog::shared();
        let state = admin_state(
            Arc::new(StubOperator {
                refund_tenant: "acme".into(),
                replayed: false,
            }),
            audit.clone(),
        );
        let err = create_operator_refund(
            user_with(&["payment.query"], Some("acme")),
            Path("attempt_1".into()),
            State(state),
            State(audit),
            Json(OperatorRefundIn {
                amount_minor: 10,
                idempotency_key: "op-1".into(),
                reason: Some("operator adjustment".into()),
            }),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, WebError::Forbidden(_)));
    }

    #[tokio::test]
    async fn operator_refund_is_tenant_scoped_at_handler() {
        let audit = MemoryAuditLog::shared();
        let state = admin_state(
            Arc::new(StubOperator {
                refund_tenant: "globex".into(),
                replayed: false,
            }),
            audit.clone(),
        );
        let err = create_operator_refund(
            user_with(&["payment.refund"], Some("acme")),
            Path("attempt_1".into()),
            State(state),
            State(audit),
            Json(OperatorRefundIn {
                amount_minor: 10,
                idempotency_key: "op-1".into(),
                reason: Some("operator adjustment".into()),
            }),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, WebError::NotFound));
    }

    #[tokio::test]
    async fn tenant_scoped_admin_rejects_missing_tenant_attr() {
        let mut state = admin_state(
            Arc::new(StubOperator {
                refund_tenant: "acme".into(),
                replayed: false,
            }),
            MemoryAuditLog::shared(),
        );
        state.tenant_scoped = true;
        let error = list_bindings(
            user_with(&["payment.access"], None),
            State(state),
            Query(ScopeQuery::default()),
        )
        .await
        .unwrap_err();
        assert!(matches!(error, WebError::Forbidden(_)));
    }

    #[tokio::test]
    async fn operator_refund_writes_audit_entry() {
        let audit = MemoryAuditLog::shared();
        let state = admin_state(
            Arc::new(StubOperator {
                refund_tenant: "acme".into(),
                replayed: false,
            }),
            audit.clone(),
        );
        let response = create_operator_refund(
            user_with(&["payment.refund"], Some("acme")),
            Path("attempt_1".into()),
            State(state),
            State(audit.clone()),
            Json(OperatorRefundIn {
                amount_minor: 10,
                idempotency_key: "op-1".into(),
                reason: Some("operator adjustment".into()),
            }),
        )
        .await
        .unwrap();
        assert_eq!(response.0["data"]["id"], "refund_op_1");
        let entries = audit.list_recent(10).await;
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].action, "payment.refund.operator");
        assert_eq!(entries[0].resource_id, "payment.refund");
        assert_eq!(entries[0].record_id.as_deref(), Some("refund_op_1"));
        assert_eq!(
            entries[0].after.as_ref().unwrap()["idempotency_key"],
            "op-1"
        );
        assert_eq!(
            entries[0].after.as_ref().unwrap()["reason"],
            "operator adjustment"
        );
    }

    #[tokio::test]
    async fn replayed_operator_refund_does_not_append_audit() {
        let audit = MemoryAuditLog::shared();
        let state = admin_state(
            Arc::new(StubOperator {
                refund_tenant: "acme".into(),
                replayed: true,
            }),
            audit.clone(),
        );
        let response = create_operator_refund(
            user_with(&["payment.refund"], Some("acme")),
            Path("attempt_1".into()),
            State(state),
            State(audit.clone()),
            Json(OperatorRefundIn {
                amount_minor: 10,
                idempotency_key: "op-1".into(),
                reason: None,
            }),
        )
        .await
        .unwrap();
        assert_eq!(response.0["data"]["id"], "refund_op_1");
        assert!(audit.list_recent(10).await.is_empty());
    }

    #[test]
    fn protected_catalog_includes_operator_refund_routes() {
        let routes = protected_route_catalog().routes().clone();
        assert!(routes.contains_key("POST /admin/payment-attempts/{id}/refunds"));
        assert!(routes.contains_key("GET /admin/payment-refunds/{id}"));
        assert!(routes.contains_key("GET /admin/payment-health"));
        assert!(routes.contains_key("GET /admin/payment-report"));
    }

    #[test]
    fn parse_report_range_rejects_inverted_and_oversized_ranges() {
        assert!(matches!(
            parse_report_range("2024-02-02", "2024-02-01"),
            Err(WebError::BadRequest(_))
        ));
        assert!(matches!(
            parse_report_range("2024-01-01", "2024-02-02"),
            Err(WebError::BadRequest(_))
        ));
        let (from, to) = parse_report_range("2024-01-01", "2024-01-02").unwrap();
        assert!(to > from);
    }

    #[test]
    fn render_payment_report_csv_has_exact_header_and_rows() {
        let attempts = vec![PaymentAttemptRecord {
            id: PaymentAttemptId::new("a1"),
            tenant_id: "acme".into(),
            method_id: PaymentMethodId::new("pm1"),
            provider: ProviderKey::wechat(),
            scene: PaymentScene::WechatNative,
            binding_id: PaymentBindingId::new("b1"),
            application_id: "app".into(),
            merchant_credential_id: "m1".into(),
            merchant_key_version_id: "k1".into(),
            config_version: 1,
            source: "orders".into(),
            payable_id: "o1".into(),
            out_trade_no: "trade-1".into(),
            amount_minor: 100,
            currency: "CNY".into(),
            status: forge_module_payment_api::PaymentAttemptStatus::Paid,
            idempotency_key: "idem".into(),
            request_sha256: "hash".into(),
            provider_trade_no: Some("wx-1".into()),
            client_action_json: None,
            failure_code: None,
            failure_message: None,
            expires_at_unix: None,
            paid_at_unix: Some(1_700_000_100),
            created_at_unix: 1_700_000_000,
            updated_at_unix: 1_700_000_100,
        }];
        let refunds = vec![crate::PaymentRefundRecord {
            id: PaymentRefundId::new("r1"),
            tenant_id: "acme".into(),
            attempt_id: PaymentAttemptId::new("a1"),
            out_refund_no: "refund-1".into(),
            amount_minor: 40,
            currency: "CNY".into(),
            status: forge_module_payment_api::PaymentRefundStatus::Succeeded,
            provider_refund_id: Some("wxr-1".into()),
            idempotency_key: "ridem".into(),
            request_sha256: "rhash".into(),
            failure_code: None,
            failure_message: None,
            created_at_unix: 1_700_000_200,
            updated_at_unix: 1_700_000_200,
        }];
        let csv = render_payment_report_csv(&attempts, &refunds);
        let mut lines = csv.lines();
        assert_eq!(
            lines.next().unwrap(),
            "kind,id,attempt_id,tenant_id,provider,scene,binding_id,out_trade_no,provider_trade_no,amount_minor,currency,status,created_at,paid_at,updated_at"
        );
        assert_eq!(lines.count(), 2);
        assert!(csv.contains("attempt,a1,"));
        assert!(csv.contains("refund,r1,a1,"));
        assert!(csv.contains(",100,CNY,paid,"));
        assert!(csv.contains(",40,CNY,succeeded,"));
    }

    #[tokio::test]
    async fn health_and_report_require_payment_access() {
        let audit = MemoryAuditLog::shared();
        let state = admin_state(
            Arc::new(StubOperator {
                refund_tenant: "acme".into(),
                replayed: false,
            }),
            audit,
        );
        let health_err = payment_health(
            user_with(&["payment.query"], Some("acme")),
            State(state.clone()),
        )
        .await
        .unwrap_err();
        assert!(matches!(health_err, WebError::Forbidden(_)));
        let report = payment_report(
            user_with(&["payment.query"], Some("acme")),
            State(state),
            Query(ReportQuery {
                from: "2024-01-01".into(),
                to: "2024-01-02".into(),
            }),
        )
        .await;
        assert!(
            matches!(report, Err(WebError::Forbidden(_))),
            "missing payment.access must forbid report export"
        );
    }

    #[test]
    fn requested_scope_requires_explicit_value_and_matches_identity_domain() {
        let global = global_user_with(&["payment.access"]);
        assert!(matches!(
            validate_requested_scope(&global, None),
            Err(WebError::BadRequest(_))
        ));
        assert!(validate_requested_scope(&global, Some("deployment")).is_ok());
        assert!(matches!(
            validate_requested_scope(&global, Some("tenant")),
            Err(WebError::Forbidden(_))
        ));
        assert!(matches!(
            validate_requested_scope(&global, Some("tenant_product")),
            Err(WebError::Forbidden(_))
        ));
        assert!(matches!(
            validate_requested_scope(&global, Some("bogus")),
            Err(WebError::BadRequest(_))
        ));

        let tenant = user_with(&["payment.access"], Some("acme"));
        assert!(matches!(
            validate_requested_scope(&tenant, None),
            Err(WebError::BadRequest(_))
        ));
        assert!(validate_requested_scope(&tenant, Some("tenant")).is_ok());
        assert!(matches!(
            validate_requested_scope(&tenant, Some("deployment")),
            Err(WebError::Forbidden(_))
        ));
        assert!(matches!(
            validate_requested_scope(&tenant, Some("tenant_product")),
            Err(WebError::Forbidden(_))
        ));
        assert!(matches!(
            validate_requested_scope(&tenant, Some("bogus")),
            Err(WebError::BadRequest(_))
        ));

        let product = product_user_with(&["payment.access"], "acme", "product-a", Some("tp-1"));
        assert!(validate_requested_scope(&product, Some("tenant_product")).is_ok());
        for raw in ["deployment", "tenant"] {
            assert!(matches!(
                validate_requested_scope(&product, Some(raw)),
                Err(WebError::Forbidden(_))
            ));
        }
        let missing_pin = product_user_with(&["payment.access"], "acme", "product-a", None);
        assert!(matches!(
            validate_requested_scope(&missing_pin, Some("tenant_product")),
            Err(WebError::Forbidden(_))
        ));
    }

    #[tokio::test]
    async fn binding_write_scope_guard_runs_before_store_access() {
        let audit = MemoryAuditLog::shared();
        let state = admin_state(
            Arc::new(StubOperator {
                refund_tenant: "acme".into(),
                replayed: false,
            }),
            audit.clone(),
        );
        let body = || BindingIn {
            data_scope: None,
            public_id: "pub_1".into(),
            application_id: "app_1".into(),
            merchant_credential_id: "merchant_1".into(),
            enabled: Some(true),
        };

        let missing = put_binding(
            user_with(&["payment.update"], Some("acme")),
            Path("binding_1".into()),
            State(state.clone()),
            State(audit.clone()),
            Json(body()),
        )
        .await
        .unwrap_err();
        assert!(matches!(missing, WebError::BadRequest(_)));

        let cross_scope = put_binding(
            user_with(&["payment.update"], Some("acme")),
            Path("binding_1".into()),
            State(state.clone()),
            State(audit.clone()),
            Json(BindingIn {
                data_scope: Some("deployment".into()),
                ..body()
            }),
        )
        .await
        .unwrap_err();
        assert!(matches!(cross_scope, WebError::Forbidden(_)));

        let global_cross = put_binding(
            global_user_with(&["payment.update"]),
            Path("binding_1".into()),
            State(state.clone()),
            State(audit.clone()),
            Json(BindingIn {
                data_scope: Some("tenant".into()),
                ..body()
            }),
        )
        .await
        .unwrap_err();
        assert!(matches!(global_cross, WebError::Forbidden(_)));

        let tenant_product_unpinned = put_binding(
            product_user_with(&["payment.update"], "acme", "product-a", None),
            Path("binding_1".into()),
            State(state.clone()),
            State(audit.clone()),
            Json(BindingIn {
                data_scope: Some("tenant_product".into()),
                ..body()
            }),
        )
        .await
        .unwrap_err();
        assert!(matches!(tenant_product_unpinned, WebError::Forbidden(_)));

        let tenant_base_product = put_binding(
            user_with(&["payment.update"], Some("acme")),
            Path("binding_1".into()),
            State(state.clone()),
            State(audit.clone()),
            Json(BindingIn {
                data_scope: Some("tenant_product".into()),
                ..body()
            }),
        )
        .await
        .unwrap_err();
        assert!(matches!(tenant_base_product, WebError::Forbidden(_)));

        let product_tenant_scope = put_binding(
            product_user_with(&["payment.update"], "acme", "product-a", Some("tp-1")),
            Path("binding_1".into()),
            State(state),
            State(audit),
            Json(BindingIn {
                data_scope: Some("tenant".into()),
                ..body()
            }),
        )
        .await
        .unwrap_err();
        assert!(matches!(product_tenant_scope, WebError::Forbidden(_)));
    }

    #[tokio::test]
    async fn deployment_and_tenant_bindings_are_isolated_without_fallback() {
        let store: Arc<dyn PaymentStore> = Arc::new(MemoryPaymentStore::new());
        let deploy = PaymentBindingRecord {
            id: PaymentBindingId::parse("binding_deploy").unwrap(),
            public_id: "pub_deploy".into(),
            tenant_id: String::new(),
            application_id: "app_deploy".into(),
            merchant_credential_id: "merchant_deploy".into(),
            enabled: true,
        };
        let tenant = PaymentBindingRecord {
            id: PaymentBindingId::parse("binding_acme").unwrap(),
            public_id: "pub_acme".into(),
            tenant_id: "acme".into(),
            application_id: "app_acme".into(),
            merchant_credential_id: "merchant_acme".into(),
            enabled: true,
        };
        store
            .upsert_binding(&PaymentConfigScope::Deployment, deploy)
            .await
            .unwrap();
        store
            .upsert_binding(
                &PaymentConfigScope::tenant("acme").unwrap(),
                tenant,
            )
            .await
            .unwrap();
        let state = admin_state_with_store(
            store,
            Arc::new(StubOperator {
                refund_tenant: "acme".into(),
                replayed: false,
            }),
            MemoryAuditLog::shared(),
        );

        let deployment = list_bindings(
            global_user_with(&["payment.access"]),
            State(state.clone()),
            Query(ScopeQuery::default()),
        )
        .await
        .unwrap();
        assert_eq!(deployment.0["data_scope"], "deployment");
        assert!(deployment.0["tenant_product_id"].is_null());
        let rows = deployment.0["data"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["public_id"], "pub_deploy");
        assert_eq!(rows[0]["data_scope"], "deployment");
        assert!(rows[0]["tenant_id"].is_null());
        assert!(rows[0]["tenant_product_id"].is_null());

        let acme = list_bindings(
            user_with(&["payment.access"], Some("acme")),
            State(state.clone()),
            Query(ScopeQuery::default()),
        )
        .await
        .unwrap();
        assert_eq!(acme.0["data_scope"], "tenant");
        assert!(acme.0["tenant_product_id"].is_null());
        let rows = acme.0["data"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["public_id"], "pub_acme");
        assert_eq!(rows[0]["data_scope"], "tenant");

        let globex = list_bindings(
            user_with(&["payment.access"], Some("globex")),
            State(state),
            Query(ScopeQuery::default()),
        )
        .await
        .unwrap();
        assert_eq!(globex.0["data_scope"], "tenant");
        assert!(globex.0["data"].as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn tenant_product_bindings_are_exact_scoped_and_isolated() {
        let store: Arc<dyn PaymentStore> = Arc::new(MemoryPaymentStore::new());
        let scopes = [
            (
                PaymentConfigScope::tenant_product("acme", "tp-1").unwrap(),
                "pub_tp1",
                "binding_tp1",
            ),
            (
                PaymentConfigScope::tenant_product("acme", "tp-2").unwrap(),
                "pub_tp2",
                "binding_tp2",
            ),
            (
                PaymentConfigScope::tenant_product("globex", "tp-3").unwrap(),
                "pub_tp3",
                "binding_tp3",
            ),
        ];
        for (scope, public_id, id) in scopes {
            store
                .upsert_binding(
                    &scope,
                    PaymentBindingRecord {
                        id: PaymentBindingId::parse(id).unwrap(),
                        public_id: public_id.into(),
                        tenant_id: scope.record_tenant_id().into(),
                        application_id: format!("app_{id}"),
                        merchant_credential_id: format!("mch_{id}"),
                        enabled: true,
                    },
                )
                .await
                .unwrap();
        }
        let state = admin_state_with_store(
            store,
            Arc::new(StubOperator {
                refund_tenant: "acme".into(),
                replayed: false,
            }),
            MemoryAuditLog::shared(),
        );

        let tp1 = product_user_with(&["payment.access"], "acme", "product-a", Some("tp-1"));
        let listed = list_bindings(
            tp1.clone(),
            State(state.clone()),
            Query(ScopeQuery::default()),
        )
        .await
        .unwrap();
        assert_eq!(listed.0["data_scope"], "tenant_product");
        assert_eq!(listed.0["tenant_id"], "acme");
        assert_eq!(listed.0["tenant_product_id"], "tp-1");
        let rows = listed.0["data"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["public_id"], "pub_tp1");
        assert_eq!(rows[0]["data_scope"], "tenant_product");
        assert_eq!(rows[0]["tenant_product_id"], "tp-1");

        // Explicit scope matches the pinned session product.
        let listed = list_bindings(
            tp1.clone(),
            State(state.clone()),
            Query(ScopeQuery {
                data_scope: Some("tenant_product".into()),
            }),
        )
        .await
        .unwrap();
        assert_eq!(listed.0["tenant_product_id"], "tp-1");

        // Product A2 in the same tenant sees only its own scope; no fallback.
        let tp2 = product_user_with(&["payment.access"], "acme", "product-b", Some("tp-2"));
        let listed = list_bindings(tp2, State(state.clone()), Query(ScopeQuery::default()))
            .await
            .unwrap();
        let rows = listed.0["data"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["public_id"], "pub_tp2");

        // Tenant base sees neither product row and cannot address tenant_product.
        let tenant_base = user_with(&["payment.access"], Some("acme"));
        let listed = list_bindings(
            tenant_base.clone(),
            State(state.clone()),
            Query(ScopeQuery::default()),
        )
        .await
        .unwrap();
        assert!(listed.0["data"].as_array().unwrap().is_empty());
        let denied = list_bindings(
            tenant_base,
            State(state.clone()),
            Query(ScopeQuery {
                data_scope: Some("tenant_product".into()),
            }),
        )
        .await
        .unwrap_err();
        assert!(matches!(denied, WebError::Forbidden(_)));

        // Product shell cannot request tenant or deployment scope.
        for raw in ["tenant", "deployment"] {
            let denied = list_bindings(
                tp1.clone(),
                State(state.clone()),
                Query(ScopeQuery {
                    data_scope: Some(raw.into()),
                }),
            )
            .await
            .unwrap_err();
            assert!(matches!(denied, WebError::Forbidden(_)), "scope {raw}");
        }

        // Product shell without a pinned tenant_product_id fails closed.
        let missing_pin = product_user_with(&["payment.access"], "acme", "product-a", None);
        let denied = list_bindings(missing_pin, State(state), Query(ScopeQuery::default()))
            .await
            .unwrap_err();
        assert!(matches!(denied, WebError::Forbidden(_)));
    }
}
