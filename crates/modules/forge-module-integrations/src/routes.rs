//! Admin HTTP surface for integration connections.

use crate::catalog::{self, catalog_json};
use crate::payment_events::{PaymentEventFilter, PaymentEventStatus, SharedPaymentEvents};
use crate::vault::{ConnectionRow, ConnectionStore};
use crate::webhooks::{SharedPaymentJobQueue, SharedPaymentMemberAuth};
use crate::SharedApply;
use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::CurrentUser;
use forge_jobs::JobEnvelope;
use forge_kernel::core::permissions_grant;
use forge_web_axum::{RouteCatalog, RouterContribution, WebError};
use http::Method;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

pub type SharedConnections = Arc<dyn ConnectionStore>;

fn require_perm(user: &CurrentUser, code: &str) -> Result<(), WebError> {
    if permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), code)
        || permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), "*")
    {
        Ok(())
    } else {
        Err(WebError::Forbidden("missing permission".into()))
    }
}

/// Map provider kind → declared fine-grained access code.
pub fn kind_access_perm(kind: &str) -> &'static str {
    match kind {
        "email" => "integrations.mail.access",
        "sms" => "integrations.sms.access",
        "storage" => "integrations.storage.access",
        "channel" => "integrations.channel.access",
        "payment" => "integrations.payment.access",
        // OIDC / unknown kinds stay behind the umbrella access code.
        // AI model connections are owned by forge.module.ai (not integrations).
        _ => "integrations.access",
    }
}

/// Mail/SMS probes must name an explicit recipient (no silent localhost defaults).
pub fn probe_kind_requires_target(kind: &str) -> bool {
    matches!(kind, "email" | "sms")
}

/// Email / SMS / storage keep one live default driver. Payment and channel
/// providers are complementary (WeChat Pay + Alipay, OA + mini-program, …)
/// and may stay enabled together.
pub fn kind_exclusive_default(kind: &str) -> bool {
    matches!(kind, "email" | "sms" | "storage")
}

/// Write/test/disable: kind permission or `*` only — umbrella list access does not substitute.
pub fn require_kind_write(user: &CurrentUser, kind: &str) -> Result<(), WebError> {
    let code = kind_access_perm(kind);
    if permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), code)
        || permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), "*")
    {
        Ok(())
    } else {
        Err(WebError::Forbidden(format!("missing permission {code}")))
    }
}

/// Read one provider: kind or umbrella (list may drill in).
fn require_kind_or_umbrella(user: &CurrentUser, kind: &str) -> Result<(), WebError> {
    let code = kind_access_perm(kind);
    if permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), code)
        || permissions_grant(
            user.user.permissions.iter().map(|s| s.as_str()),
            "integrations.access",
        )
        || permissions_grant(user.user.permissions.iter().map(|s| s.as_str()), "*")
    {
        Ok(())
    } else {
        Err(WebError::Forbidden(format!("missing permission {code}")))
    }
}

fn mask_row(row: &ConnectionRow) -> Value {
    json!({
        "id": row.id,
        "provider_key": row.provider_key,
        "kind": row.kind,
        "enabled": row.enabled,
        "config": row.config_json,
        "status": row.status,
        "source": row.source,
        "last_probe_at": row.last_probe_at,
        "last_probe_error": row.last_probe_error,
        "last_secret_rotated_at": row.last_secret_rotated_at,
        "secrets_configured": row.secret_fields,
    })
}

fn provider_json(def: &catalog::ProviderDef, connection: Option<Value>) -> Value {
    json!({
        "provider_key": def.provider_key,
        "kind": def.kind,
        "title": { "zh-CN": def.title_zh, "en-US": def.title_en },
        "description": { "zh-CN": def.description_zh, "en-US": def.description_en },
        "probe_mode": def.probe_mode,
        "secret_fields": def.secret_fields(),
        "config_fields": def.config_fields(),
        "fields": def.fields.iter().map(catalog::field_json).collect::<Vec<_>>(),
        "connection": connection,
    })
}

async fn list_catalog(
    user: CurrentUser,
    State(store): State<SharedConnections>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    let requested_kind = params.get("kind").map(String::as_str);
    match requested_kind {
        Some(kind) => require_kind_or_umbrella(&user, kind)?,
        None => require_perm(&user, "integrations.access")?,
    }
    let rows = store.list().await.map_err(WebError::Internal)?;
    let by_key: BTreeMap<_, _> = rows
        .into_iter()
        .map(|r| (r.provider_key.clone(), r))
        .collect();
    let providers: Vec<Value> = catalog::catalog()
        .iter()
        .filter(|def| requested_kind.is_none_or(|kind| def.kind == kind))
        .map(|def| {
            let conn = by_key.get(def.provider_key).map(mask_row);
            provider_json(def, conn)
        })
        .collect();
    Ok(Json(json!({
        "catalog": catalog_json(),
        "providers": providers,
    })))
}

async fn get_one(
    user: CurrentUser,
    Path(provider_key): Path<String>,
    State(store): State<SharedConnections>,
) -> Result<Json<Value>, WebError> {
    let def = catalog::find(&provider_key).ok_or(WebError::NotFound)?;
    require_kind_or_umbrella(&user, def.kind)?;
    let conn = store
        .get(&provider_key)
        .await
        .map_err(WebError::Internal)?
        .map(|r| mask_row(&r));
    Ok(Json(provider_json(def, conn)))
}

#[derive(Deserialize)]
struct UpsertIn {
    enabled: Option<bool>,
    config: Option<Value>,
    /// Omit key = keep; empty string = clear; non-empty = set.
    secrets: Option<BTreeMap<String, Option<String>>>,
}

async fn put_one(
    user: CurrentUser,
    Path(provider_key): Path<String>,
    State(store): State<SharedConnections>,
    State(apply): State<SharedApply>,
    State(audit): State<SharedAudit>,
    Json(body): Json<UpsertIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.update")?;
    let def = catalog::find(&provider_key).ok_or(WebError::NotFound)?;
    require_kind_write(&user, def.kind)?;
    let before_row = store.get(&provider_key).await.map_err(WebError::Internal)?;
    let before = before_row.as_ref().map(mask_row);
    let enabled = body.enabled.unwrap_or(true);
    let config = body.config.unwrap_or_else(|| json!({}));
    let secrets = body.secrets.unwrap_or_default();
    let config_obj = config
        .as_object()
        .ok_or_else(|| WebError::BadRequest("config must be a JSON object".into()))?;
    for key in config_obj.keys() {
        if !def
            .fields
            .iter()
            .any(|field| field.key == key && !field.secret)
        {
            return Err(WebError::BadRequest(format!(
                "unknown config field `{key}`"
            )));
        }
    }
    for key in secrets.keys() {
        if !def
            .fields
            .iter()
            .any(|field| field.key == key && field.secret)
        {
            return Err(WebError::BadRequest(format!(
                "unknown secret field `{key}`"
            )));
        }
    }
    validate_provider_fields(def, config_obj, &secrets, before.as_ref())?;
    // Audit never records plaintext secrets — only which fields were touched.
    let secret_touch: Vec<String> = secrets
        .iter()
        .map(|(k, v)| {
            if v.as_ref().map(|s| s.is_empty()).unwrap_or(true) {
                format!("{k}:clear")
            } else {
                format!("{k}:set")
            }
        })
        .collect();

    let row = store
        .upsert(&provider_key, def.kind, enabled, config, secrets)
        .await
        .map_err(WebError::Internal)?;
    match apply.after_save(&provider_key).await {
        Ok(()) => {
            if enabled && kind_exclusive_default(def.kind) {
                // Exclusive kinds: switch only after the new driver applies so a
                // failed activation cannot leave the capability without a
                // previously working default. Concurrent kinds (payment /
                // channel) keep sibling providers enabled.
                for other in store.list().await.map_err(WebError::Internal)? {
                    if other.kind == def.kind && other.provider_key != provider_key && other.enabled
                    {
                        store
                            .set_enabled(&other.provider_key, false)
                            .await
                            .map_err(WebError::Internal)?;
                    }
                }
            }
            store
                .record_apply(&provider_key, true, None)
                .await
                .map_err(WebError::Internal)?;
        }
        Err(e) => {
            if enabled {
                let _ = store.set_enabled(&provider_key, false).await;
            }
            store
                .record_apply(&provider_key, false, Some(e.clone()))
                .await
                .map_err(WebError::Internal)?;
            append_audit(
                &*audit,
                Some(&user.user.id),
                "integrations.connection",
                Some(&provider_key),
                "apply_failed",
                before.clone(),
                Some(json!({
                    "error": e,
                    "secret_fields_touched": secret_touch,
                })),
            )
            .await?;
            return Err(WebError::BadRequest(format!("saved but apply failed: {e}")));
        }
    }
    let after = store
        .get(&provider_key)
        .await
        .map_err(WebError::Internal)?
        .map(|r| mask_row(&r))
        .unwrap_or_else(|| mask_row(&row));
    append_audit(
        &*audit,
        Some(&user.user.id),
        "integrations.connection",
        Some(&provider_key),
        "update",
        before,
        Some(json!({
            "connection": after,
            "secret_fields_touched": secret_touch,
        })),
    )
    .await?;
    Ok(Json(after))
}

async fn disable_one(
    user: CurrentUser,
    Path(provider_key): Path<String>,
    State(store): State<SharedConnections>,
    State(apply): State<SharedApply>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.update")?;
    let def = catalog::find(&provider_key).ok_or(WebError::NotFound)?;
    require_kind_write(&user, def.kind)?;
    let before_row = store.get(&provider_key).await.map_err(WebError::Internal)?;
    let before = before_row.as_ref().map(mask_row);
    store
        .set_enabled(&provider_key, false)
        .await
        .map_err(WebError::Internal)?;
    match apply.after_save(&provider_key).await {
        Ok(()) => {
            store
                .record_apply(&provider_key, true, None)
                .await
                .map_err(WebError::Internal)?;
        }
        Err(e) => {
            if before_row.as_ref().is_some_and(|row| row.enabled) {
                let _ = store.set_enabled(&provider_key, true).await;
            }
            store
                .record_apply(&provider_key, false, Some(e.clone()))
                .await
                .map_err(WebError::Internal)?;
            append_audit(
                &*audit,
                Some(&user.user.id),
                "integrations.connection",
                Some(&provider_key),
                "apply_failed",
                before.clone(),
                Some(json!({ "error": e, "enabled": false })),
            )
            .await?;
            return Err(WebError::BadRequest(format!(
                "disabled but apply failed: {e}"
            )));
        }
    }
    append_audit(
        &*audit,
        Some(&user.user.id),
        "integrations.connection",
        Some(&provider_key),
        "disable",
        before,
        Some(json!({ "enabled": false })),
    )
    .await?;
    Ok(Json(json!({ "ok": true, "enabled": false })))
}

fn non_empty_string(config: &serde_json::Map<String, Value>, key: &str) -> bool {
    config
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .is_some_and(|value| !value.is_empty())
}

fn validate_provider_fields(
    def: &catalog::ProviderDef,
    config: &serde_json::Map<String, Value>,
    secrets: &BTreeMap<String, Option<String>>,
    before: Option<&Value>,
) -> Result<(), WebError> {
    let configured_secrets: Vec<&str> = before
        .and_then(|row| row.get("secrets_configured"))
        .and_then(Value::as_array)
        .map(|values| values.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    for field in def.fields {
        let conditionally_required = field
            .required_when
            .is_some_and(|(key, equals)| config.get(key).and_then(Value::as_str) == Some(equals));
        let required = field.required || conditionally_required;
        if field.secret {
            let supplied = secrets
                .get(field.key)
                .and_then(Option::as_ref)
                .is_some_and(|value| !value.trim().is_empty());
            let already_configured = configured_secrets.contains(&field.key);
            if required && !supplied && !already_configured {
                return Err(WebError::BadRequest(format!("{} is required", field.key)));
            }
            continue;
        }
        let value = config.get(field.key);
        if required && !non_empty_string(config, field.key) && field.control != "switch" {
            return Err(WebError::BadRequest(format!("{} is required", field.key)));
        }
        let Some(value) = value else {
            continue;
        };
        match field.control {
            "number" => {
                let valid = value
                    .as_u64()
                    .map(|number| number > 0 && number <= u16::MAX as u64)
                    .unwrap_or_else(|| {
                        value
                            .as_str()
                            .and_then(|raw| raw.parse::<u16>().ok())
                            .is_some_and(|number| number > 0)
                    });
                if !valid {
                    return Err(WebError::BadRequest(format!(
                        "{} must be a positive port number",
                        field.key
                    )));
                }
            }
            "switch" => {
                if !value.is_boolean() {
                    return Err(WebError::BadRequest(format!(
                        "{} must be a boolean",
                        field.key
                    )));
                }
            }
            "select" => {
                let raw = value.as_str().unwrap_or_default();
                if !field.options.iter().any(|option| *option == raw) {
                    return Err(WebError::BadRequest(format!(
                        "{} must be one of: {}",
                        field.key,
                        field.options.join(", ")
                    )));
                }
            }
            "email" if !value.as_str().unwrap_or_default().contains('@') => {
                return Err(WebError::BadRequest(format!(
                    "{} must be an email address",
                    field.key
                )));
            }
            "url"
                if !value.as_str().unwrap_or_default().starts_with("http://")
                    && !value.as_str().unwrap_or_default().starts_with("https://") =>
            {
                return Err(WebError::BadRequest(format!(
                    "{} must be an http(s) URL",
                    field.key
                )));
            }
            _ => {}
        }
    }
    Ok(())
}

#[derive(Deserialize)]
struct TestIn {
    /// Required for email/SMS probes.
    target: Option<String>,
}

async fn test_one(
    user: CurrentUser,
    Path(provider_key): Path<String>,
    State(store): State<SharedConnections>,
    State(apply): State<SharedApply>,
    Json(body): Json<TestIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.update")?;
    let def = catalog::find(&provider_key).ok_or(WebError::NotFound)?;
    require_kind_write(&user, def.kind)?;
    let target = body
        .target
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if probe_kind_requires_target(def.kind) && target.is_none() {
        return Err(WebError::BadRequest(
            "target is required for mail/SMS connectivity tests".into(),
        ));
    }
    let row = store
        .get(&provider_key)
        .await
        .map_err(WebError::Internal)?
        .ok_or_else(|| WebError::BadRequest("save connection before testing".into()))?;

    let (ok, err) = if !row.enabled {
        (false, Some("provider disabled".into()))
    } else {
        match apply.probe(&provider_key, target).await {
            Ok(()) => (true, None),
            Err(e) => (false, Some(e)),
        }
    };
    store
        .record_probe(&provider_key, ok, err.clone())
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({
        "ok": ok,
        "provider_key": provider_key,
        "mode": "connectivity",
        "target": target,
        "error": err,
    })))
}

async fn list_payment_events(
    user: CurrentUser,
    State(events): State<SharedPaymentEvents>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.payment.access")?;
    let start = params
        .get("_start")
        .or_else(|| params.get("start"))
        .and_then(|s| s.parse().ok())
        .unwrap_or(0u64);
    let limit = params
        .get("_limit")
        .or_else(|| params.get("limit"))
        .and_then(|s| s.parse().ok())
        .unwrap_or(20u64)
        .clamp(1, 100);
    let status = match params.get("status").map(String::as_str) {
        None | Some("") => None,
        Some("claimed") => Some(PaymentEventStatus::Claimed),
        Some("enqueued") => Some(PaymentEventStatus::Enqueued),
        Some("enqueue_failed") => Some(PaymentEventStatus::EnqueueFailed),
        Some("ignored") => Some(PaymentEventStatus::Ignored),
        Some(other) => {
            return Err(WebError::BadRequest(format!(
                "unknown payment event status `{other}`"
            )));
        }
    };
    let filter = PaymentEventFilter {
        provider: params.get("provider").cloned().filter(|s| !s.is_empty()),
        status,
    };
    let (rows, total) = events
        .list_filtered(start, limit, &filter)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": rows, "total": total })))
}

#[derive(Deserialize)]
struct PaymentEventPath {
    provider: String,
    event_id: String,
}

async fn get_payment_event(
    user: CurrentUser,
    Path(path): Path<PaymentEventPath>,
    State(events): State<SharedPaymentEvents>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.payment.access")?;
    let row = events
        .get(&path.provider, &path.event_id)
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    Ok(Json(json!({ "data": row })))
}

async fn redrive_payment_event(
    user: CurrentUser,
    Path(path): Path<PaymentEventPath>,
    State(events): State<SharedPaymentEvents>,
    State(queue): State<SharedPaymentJobQueue>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.update")?;
    require_kind_write(&user, "payment")?;
    let row = events
        .get(&path.provider, &path.event_id)
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    let Some(queue) = queue.as_ref() else {
        return Err(WebError::Unavailable("payment job queue not bound".into()));
    };
    let out_trade_no = row
        .out_trade_no
        .clone()
        .unwrap_or_else(|| row.event_id.clone());
    let payload = json!({
        "provider": row.provider,
        "event_id": row.event_id,
        "out_trade_no": out_trade_no,
        "amount_cents": row.amount_cents,
        "trade_state": row.trade_state,
        "redrive": true,
    });
    match queue
        .enqueue(JobEnvelope::new("payment.settled", payload))
        .await
    {
        Ok(_) => {
            events
                .mark_enqueued(&path.provider, &path.event_id)
                .await
                .map_err(WebError::Internal)?;
            Ok(Json(json!({ "ok": true, "status": "enqueued" })))
        }
        Err(e) => {
            events
                .mark_enqueue_failed(&path.provider, &path.event_id, &e.to_string())
                .await
                .map_err(WebError::Internal)?;
            Err(WebError::Unavailable(format!(
                "payment.settled enqueue failed: {e}"
            )))
        }
    }
}

#[derive(Clone)]
pub struct IntegrationsHttpState {
    pub connections: SharedConnections,
    pub apply: SharedApply,
    pub audit: SharedAudit,
    pub events: SharedPaymentEvents,
    pub queue: SharedPaymentJobQueue,
    pub member_auth: SharedPaymentMemberAuth,
}

macro_rules! integ_from_ref {
    ($field:ident, $ty:ty) => {
        impl axum::extract::FromRef<IntegrationsHttpState> for $ty {
            fn from_ref(state: &IntegrationsHttpState) -> Self {
                state.$field.clone()
            }
        }
    };
}
integ_from_ref!(connections, SharedConnections);
integ_from_ref!(apply, SharedApply);
integ_from_ref!(audit, SharedAudit);
integ_from_ref!(events, SharedPaymentEvents);
integ_from_ref!(queue, SharedPaymentJobQueue);
integ_from_ref!(member_auth, SharedPaymentMemberAuth);

/// Protected integrations routes (state already applied).
pub fn protected_routes(state: IntegrationsHttpState) -> RouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/admin/integrations")
        .route(Method::GET, "/admin/integrations/{provider_key}")
        .route(Method::PUT, "/admin/integrations/{provider_key}")
        .route(Method::POST, "/admin/integrations/{provider_key}/disable")
        .route(Method::POST, "/admin/integrations/{provider_key}/test")
        .route(Method::GET, "/admin/payment-events")
        .route(Method::GET, "/admin/payment-events/{provider}/{event_id}")
        .route(
            Method::POST,
            "/admin/payment-events/{provider}/{event_id}/redrive",
        );
    let router = Router::new()
        .route("/admin/integrations", get(list_catalog))
        .route(
            "/admin/integrations/{provider_key}",
            get(get_one).put(put_one),
        )
        .route(
            "/admin/integrations/{provider_key}/disable",
            post(disable_one),
        )
        .route("/admin/integrations/{provider_key}/test", post(test_one))
        .route("/admin/payment-events", get(list_payment_events))
        .route(
            "/admin/payment-events/{provider}/{event_id}",
            get(get_payment_event),
        )
        .route(
            "/admin/payment-events/{provider}/{event_id}/redrive",
            post(redrive_payment_event),
        )
        .with_state(state);
    RouterContribution::new(router, catalog)
}
