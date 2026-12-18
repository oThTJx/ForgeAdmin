//! Admin HTTP surface for integration connections.

use crate::admin_config::IntegrationAdminStore;
use crate::catalog::{self, catalog_json};
use crate::vault::{ConnectionRow, ConnectionScope, ConnectionStore};
use crate::verification_policy::{
    VerificationPolicy, VerificationPolicyStore, VerificationTestInbox,
};
use crate::{IntegrationConfigChangeSlot, SharedApply};
use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::{has_permission, require_permission as require_perm, CurrentUser};
use forge_web_axum::{RouteCatalog, RouterContribution, WebError};
use http::Method;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

pub type SharedIntegrationAdmin = Arc<dyn IntegrationAdminStore>;

pub type SharedConnections = Arc<dyn ConnectionStore>;
pub type SharedVerificationPolicies = Arc<dyn VerificationPolicyStore>;
pub type SharedVerificationTestInbox = Arc<dyn VerificationTestInbox>;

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
    if has_permission(user, code) {
        Ok(())
    } else {
        Err(WebError::Forbidden(format!("missing permission {code}")))
    }
}

/// Read one provider: kind or umbrella (list may drill in).
fn require_kind_or_umbrella(user: &CurrentUser, kind: &str) -> Result<(), WebError> {
    let code = kind_access_perm(kind);
    if has_permission(user, code) || has_permission(user, "integrations.access") {
        Ok(())
    } else {
        Err(WebError::Forbidden(format!("missing permission {code}")))
    }
}

fn mask_row(row: &ConnectionRow) -> Value {
    json!({
        "id": row.id,
        "data_scope": row.data_scope,
        "tenant_id": row.tenant_id,
        "tenant_product_id": row.tenant_product_id,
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

fn optional_filter<'a>(raw: Option<&'a str>) -> Option<&'a str> {
    raw.map(str::trim).filter(|value| !value.is_empty())
}

/// Resolve the explicit connection scope for a request.
///
/// - `deployment` requires the control shell (`TenantBinding::Global`) and takes
///   no tenant / tenant-product id.
/// - `tenant` requires a tenant-base shell (tenant binding, no bound product)
///   and pins the scope to the session tenant; conflicting ids are rejected.
/// - `tenant_product` requires a product shell (`product_id.is_some()`) with a
///   trusted session `tenant_product_id()`; requested ids must match the pinned
///   session values.
///
/// Missing or unknown scopes are explicit 400s; cross-scope requests are 403.
/// There is no implicit fallback to deployment or tenant rows.
fn resolve_connection_scope(
    user: &CurrentUser,
    requested_scope: Option<&str>,
    requested_tenant: Option<&str>,
    requested_tenant_product: Option<&str>,
) -> Result<ConnectionScope, WebError> {
    let raw = requested_scope
        .ok_or_else(|| WebError::BadRequest("data_scope_required".into()))?;
    let requested_tenant = optional_filter(requested_tenant);
    let requested_tenant_product = optional_filter(requested_tenant_product);
    match raw {
        "deployment" => {
            if !matches!(user.tenant, forge_auth::TenantBinding::Global) {
                return Err(WebError::Forbidden("data_scope_forbidden".into()));
            }
            if requested_tenant.is_some() {
                return Err(WebError::BadRequest("deployment_takes_no_tenant".into()));
            }
            if requested_tenant_product.is_some() {
                return Err(WebError::BadRequest(
                    "deployment_takes_no_tenant_product".into(),
                ));
            }
            Ok(ConnectionScope::Deployment)
        }
        "tenant" => {
            let forge_auth::TenantBinding::Tenant { tenant_id } = &user.tenant else {
                return Err(WebError::Forbidden("data_scope_forbidden".into()));
            };
            let tenant = forge_kernel::core::validate_tenant_id(tenant_id)
                .map_err(|_| WebError::Forbidden("tenant_invalid".into()))?;
            if user.product_id.is_some() {
                return Err(WebError::Forbidden("data_scope_forbidden".into()));
            }
            if let Some(requested) = requested_tenant {
                if requested != tenant {
                    return Err(WebError::Forbidden("data_scope_forbidden".into()));
                }
            }
            if requested_tenant_product.is_some() {
                return Err(WebError::Forbidden("data_scope_forbidden".into()));
            }
            ConnectionScope::tenant(tenant)
                .map_err(|_| WebError::Forbidden("tenant_invalid".into()))
        }
        "tenant_product" => {
            let forge_auth::TenantBinding::Tenant { tenant_id } = &user.tenant else {
                return Err(WebError::Forbidden("data_scope_forbidden".into()));
            };
            let tenant = forge_kernel::core::validate_tenant_id(tenant_id)
                .map_err(|_| WebError::Forbidden("tenant_invalid".into()))?;
            if user.product_id.is_none() {
                return Err(WebError::Forbidden("data_scope_forbidden".into()));
            }
            let product = user
                .tenant_product_id()
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .ok_or_else(|| WebError::Forbidden("tenant_product_required".into()))?;
            if let Some(requested) = requested_tenant {
                if requested != tenant {
                    return Err(WebError::Forbidden("data_scope_forbidden".into()));
                }
            }
            if let Some(requested) = requested_tenant_product {
                if requested != product {
                    return Err(WebError::Forbidden("data_scope_forbidden".into()));
                }
            }
            ConnectionScope::tenant_product(tenant, product)
                .map_err(|_| WebError::Forbidden("tenant_product_invalid".into()))
        }
        _ => Err(WebError::BadRequest("invalid_data_scope".into())),
    }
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
    let scope = resolve_connection_scope(
        &user,
        params.get("data_scope").map(String::as_str),
        params.get("tenant_id").map(String::as_str),
        params.get("tenant_product_id").map(String::as_str),
    )?;
    let rows = store.list(&scope).await.map_err(WebError::Internal)?;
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
        "data_scope": scope.as_str(),
        "tenant_id": scope.tenant_id(),
        "tenant_product_id": scope.tenant_product_id(),
        "catalog": catalog_json(),
        "providers": providers,
    })))
}

async fn get_one(
    user: CurrentUser,
    Path(provider_key): Path<String>,
    Query(params): Query<BTreeMap<String, String>>,
    State(store): State<SharedConnections>,
) -> Result<Json<Value>, WebError> {
    let def = catalog::find(&provider_key).ok_or(WebError::NotFound)?;
    require_kind_or_umbrella(&user, def.kind)?;
    let scope = resolve_connection_scope(
        &user,
        params.get("data_scope").map(String::as_str),
        params.get("tenant_id").map(String::as_str),
        params.get("tenant_product_id").map(String::as_str),
    )?;
    let conn = store
        .get(&scope, &provider_key)
        .await
        .map_err(WebError::Internal)?
        .map(|r| mask_row(&r));
    Ok(Json(provider_json(def, conn)))
}

#[derive(Deserialize)]
struct UpsertIn {
    #[serde(default)]
    data_scope: Option<String>,
    #[serde(default)]
    tenant_id: Option<String>,
    #[serde(default)]
    tenant_product_id: Option<String>,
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
    let scope = resolve_connection_scope(
        &user,
        body.data_scope.as_deref(),
        body.tenant_id.as_deref(),
        body.tenant_product_id.as_deref(),
    )?;
    let before_row = store
        .get(&scope, &provider_key)
        .await
        .map_err(WebError::Internal)?;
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
        .upsert(&scope, &provider_key, def.kind, enabled, config, secrets)
        .await
        .map_err(WebError::Internal)?;
    match apply.after_save(&provider_key).await {
        Ok(()) => {
            if enabled && kind_exclusive_default(def.kind) {
                // Exclusive kinds: switch only after the new driver applies so a
                // failed activation cannot leave the capability without a
                // previously working default. Concurrent kinds (payment /
                // channel) keep sibling providers enabled.
                for other in store.list(&scope).await.map_err(WebError::Internal)? {
                    if other.kind == def.kind && other.provider_key != provider_key && other.enabled
                    {
                        store
                            .set_enabled(&scope, &other.provider_key, false)
                            .await
                            .map_err(WebError::Internal)?;
                    }
                }
            }
            store
                .record_apply(&scope, &provider_key, true, None)
                .await
                .map_err(WebError::Internal)?;
        }
        Err(e) => {
            if enabled {
                let _ = store.set_enabled(&scope, &provider_key, false).await;
            }
            store
                .record_apply(&scope, &provider_key, false, Some(e.clone()))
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
                    "data_scope": scope.as_str(),
                    "tenant_id": scope.tenant_id(),
                    "tenant_product_id": scope.tenant_product_id(),
                    "error": e,
                    "secret_fields_touched": secret_touch,
                })),
            )
            .await?;
            return Err(WebError::BadRequest(format!("saved but apply failed: {e}")));
        }
    }
    let after = store
        .get(&scope, &provider_key)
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
            "data_scope": scope.as_str(),
            "tenant_id": scope.tenant_id(),
            "tenant_product_id": scope.tenant_product_id(),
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
    Query(params): Query<BTreeMap<String, String>>,
    State(store): State<SharedConnections>,
    State(apply): State<SharedApply>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.update")?;
    let def = catalog::find(&provider_key).ok_or(WebError::NotFound)?;
    require_kind_write(&user, def.kind)?;
    let scope = resolve_connection_scope(
        &user,
        params.get("data_scope").map(String::as_str),
        params.get("tenant_id").map(String::as_str),
        params.get("tenant_product_id").map(String::as_str),
    )?;
    let before_row = store
        .get(&scope, &provider_key)
        .await
        .map_err(WebError::Internal)?;
    let before = before_row.as_ref().map(mask_row);
    store
        .set_enabled(&scope, &provider_key, false)
        .await
        .map_err(WebError::Internal)?;
    match apply.after_save(&provider_key).await {
        Ok(()) => {
            store
                .record_apply(&scope, &provider_key, true, None)
                .await
                .map_err(WebError::Internal)?;
        }
        Err(e) => {
            if before_row.as_ref().is_some_and(|row| row.enabled) {
                let _ = store.set_enabled(&scope, &provider_key, true).await;
            }
            store
                .record_apply(&scope, &provider_key, false, Some(e.clone()))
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
                    "data_scope": scope.as_str(),
                    "tenant_id": scope.tenant_id(),
                    "tenant_product_id": scope.tenant_product_id(),
                    "error": e,
                    "enabled": false,
                })),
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
        Some(json!({
            "data_scope": scope.as_str(),
            "tenant_id": scope.tenant_id(),
            "tenant_product_id": scope.tenant_product_id(),
            "enabled": false,
        })),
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
                if !field.options.contains(&raw) {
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
    #[serde(default)]
    data_scope: Option<String>,
    #[serde(default)]
    tenant_id: Option<String>,
    #[serde(default)]
    tenant_product_id: Option<String>,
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
    let scope = resolve_connection_scope(
        &user,
        body.data_scope.as_deref(),
        body.tenant_id.as_deref(),
        body.tenant_product_id.as_deref(),
    )?;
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
        .get(&scope, &provider_key)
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
        .record_probe(&scope, &provider_key, ok, err.clone())
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({
        "ok": ok,
        "provider_key": provider_key,
        "mode": def.probe_mode,
        "target": target,
        "data_scope": scope.as_str(),
        "tenant_id": scope.tenant_id(),
        "tenant_product_id": scope.tenant_product_id(),
        "error": err,
    })))
}

fn parse_verification_channel(
    raw: &str,
) -> Result<forge_module_messaging_api::VerificationChannel, WebError> {
    match raw {
        "email" => Ok(forge_module_messaging_api::VerificationChannel::Email),
        "sms" => Ok(forge_module_messaging_api::VerificationChannel::Sms),
        _ => Err(WebError::BadRequest("channel must be email or sms".into())),
    }
}

fn verification_policy_json(policy: &VerificationPolicy) -> Value {
    json!({
        "channel": policy.channel,
        "test_mode": policy.test_mode,
        "test_recipients": policy.test_recipients,
    })
}

async fn list_verification_policies(
    user: CurrentUser,
    State(policies): State<SharedVerificationPolicies>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.access")?;
    let email = policies
        .get(forge_module_messaging_api::VerificationChannel::Email)
        .await
        .map_err(WebError::Internal)?;
    let sms = policies
        .get(forge_module_messaging_api::VerificationChannel::Sms)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({
        "data": [
            verification_policy_json(&email),
            verification_policy_json(&sms),
        ]
    })))
}

#[derive(Deserialize)]
struct VerificationPolicyIn {
    test_mode: bool,
    #[serde(default)]
    test_recipients: Vec<String>,
}

async fn put_verification_policy(
    user: CurrentUser,
    Path(channel): Path<String>,
    State(policies): State<SharedVerificationPolicies>,
    State(audit): State<SharedAudit>,
    Json(body): Json<VerificationPolicyIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.update")?;
    let channel = parse_verification_channel(&channel)?;
    require_kind_write(&user, channel.as_str())?;
    let before = policies.get(channel).await.map_err(WebError::Internal)?;
    let policy = VerificationPolicy::try_new(channel, body.test_mode, body.test_recipients)
        .map_err(WebError::BadRequest)?;
    let updated = policies.put(policy).await.map_err(WebError::BadRequest)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "integrations.verification_policy",
        Some(channel.as_str()),
        "update",
        Some(verification_policy_json(&before)),
        Some(verification_policy_json(&updated)),
    )
    .await?;
    Ok(Json(json!({ "data": verification_policy_json(&updated) })))
}

async fn list_verification_test_messages(
    user: CurrentUser,
    State(inbox): State<SharedVerificationTestInbox>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.access")?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let messages = inbox.list(now).await.map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": messages })))
}

async fn reveal_verification_test_message(
    user: CurrentUser,
    Path(id): Path<String>,
    State(inbox): State<SharedVerificationTestInbox>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.verification_test.reveal")?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let code = inbox
        .reveal(&id, now, &user.user.id)
        .await
        .map_err(WebError::BadRequest)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "integrations.verification_test_message",
        Some(&id),
        "reveal",
        None,
        Some(json!({ "revealed": true })),
    )
    .await?;
    Ok(Json(json!({ "code": code })))
}

fn config_tenant(user: &CurrentUser, tenant_scoped: bool) -> Result<String, WebError> {
    if has_permission(user, "*") {
        return Ok(forge_kernel::core::attrs_tenant_context(&user.user.attrs)
            .map(str::to_string)
            .unwrap_or_else(|| forge_kernel::core::SINGLE_TENANT_ID.to_string()));
    }
    match forge_kernel::core::attrs_tenant(&user.user.attrs) {
        Some(tenant) => forge_kernel::core::validate_tenant_id(tenant)
            .map_err(|_| WebError::Forbidden("tenant_invalid".into())),
        None if tenant_scoped => Err(WebError::Forbidden("tenant_required".into())),
        None => Ok(forge_kernel::core::SINGLE_TENANT_ID.to_string()),
    }
}

/// Resolve the explicit tenant / tenant-product scope for payment config records.
///
/// Session shell pins the scope: a product shell (`product_id.is_some()`) maps to
/// `tenant_product` using the trusted pinned `tenant_product_id()`; other shells
/// keep the legacy tenant resolution. Explicit request fields must match the
/// pinned session; there is no cross-scope fallback.
fn resolve_config_scope(
    user: &CurrentUser,
    tenant_scoped: bool,
    requested_scope: Option<&str>,
    requested_tenant: Option<&str>,
    requested_tenant_product: Option<&str>,
) -> Result<ConnectionScope, WebError> {
    let requested_tenant = optional_filter(requested_tenant);
    let requested_tenant_product = optional_filter(requested_tenant_product);
    let session = if user.product_id.is_some() {
        let forge_auth::TenantBinding::Tenant { tenant_id } = &user.tenant else {
            return Err(WebError::Forbidden("data_scope_forbidden".into()));
        };
        let tenant = forge_kernel::core::validate_tenant_id(tenant_id)
            .map_err(|_| WebError::Forbidden("tenant_invalid".into()))?;
        let product = user
            .tenant_product_id()
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .ok_or_else(|| WebError::Forbidden("tenant_product_required".into()))?;
        ConnectionScope::tenant_product(tenant, product)
            .map_err(|_| WebError::Forbidden("tenant_product_invalid".into()))?
    } else {
        let tenant = config_tenant(user, tenant_scoped)?;
        ConnectionScope::tenant(tenant)
            .map_err(|_| WebError::Forbidden("tenant_invalid".into()))?
    };
    if let Some(raw) = requested_scope {
        match raw {
            "deployment" | "tenant" | "tenant_product" => {
                if raw != session.as_str() {
                    return Err(WebError::Forbidden("data_scope_forbidden".into()));
                }
            }
            _ => return Err(WebError::BadRequest("invalid_data_scope".into())),
        }
    }
    if let Some(requested) = requested_tenant {
        if session.tenant_id() != Some(requested) {
            return Err(WebError::Forbidden("data_scope_forbidden".into()));
        }
    }
    if let Some(requested) = requested_tenant_product {
        if session.tenant_product_id() != Some(requested) {
            return Err(WebError::Forbidden("data_scope_forbidden".into()));
        }
    }
    Ok(session)
}

fn validate_application_identity(
    existing: &forge_module_integrations_api::IntegrationApplication,
    next: &forge_module_integrations_api::IntegrationApplication,
) -> Result<(), String> {
    if existing.provider != next.provider
        || existing.app_type != next.app_type
        || existing.app_id != next.app_id
    {
        return Err(
            "provider application identity is immutable; create a new application instead".into(),
        );
    }
    Ok(())
}

fn validate_merchant_identity(
    existing: &forge_module_integrations_api::MerchantCredential,
    next: &forge_module_integrations_api::MerchantCredential,
) -> Result<(), String> {
    if existing.provider != next.provider || existing.merchant_id != next.merchant_id {
        return Err(
            "provider merchant identity is immutable; create a new merchant credential instead"
                .into(),
        );
    }
    Ok(())
}

#[derive(Deserialize)]
struct ApplicationIn {
    #[serde(default)]
    data_scope: Option<String>,
    #[serde(default)]
    tenant_id: Option<String>,
    #[serde(default)]
    tenant_product_id: Option<String>,
    provider: String,
    app_type: String,
    app_id: String,
    display_name: String,
    enabled: Option<bool>,
    secrets: Option<BTreeMap<String, Option<String>>>,
}

fn application_type(
    raw: &str,
) -> Result<forge_module_integrations_api::IntegrationApplicationType, WebError> {
    match raw {
        "wechat_oa" => {
            Ok(forge_module_integrations_api::IntegrationApplicationType::WechatOfficialAccount)
        }
        "wechat_mnp" => {
            Ok(forge_module_integrations_api::IntegrationApplicationType::WechatMiniProgram)
        }
        "wechat_app" => {
            Ok(forge_module_integrations_api::IntegrationApplicationType::WechatMobileApp)
        }
        "alipay_app" => {
            Ok(forge_module_integrations_api::IntegrationApplicationType::AlipayApplication)
        }
        other => Err(WebError::BadRequest(format!("unknown app_type `{other}`"))),
    }
}

async fn list_integration_applications(
    user: CurrentUser,
    State(http): State<IntegrationsHttpState>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.payment.access")?;
    let scope = resolve_config_scope(
        &user,
        http.tenant_scoped,
        params.get("data_scope").map(String::as_str),
        params.get("tenant_id").map(String::as_str),
        params.get("tenant_product_id").map(String::as_str),
    )?;
    let rows = http
        .config
        .list_applications(&scope)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({
        "data": rows,
        "data_scope": scope.as_str(),
        "tenant_id": scope.tenant_id(),
        "tenant_product_id": scope.tenant_product_id(),
    })))
}

async fn put_integration_application(
    user: CurrentUser,
    Path(id): Path<String>,
    State(http): State<IntegrationsHttpState>,
    State(config_change): State<IntegrationConfigChangeSlot>,
    State(audit): State<SharedAudit>,
    Json(body): Json<ApplicationIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.update")?;
    require_kind_write(&user, "payment")?;
    let scope = resolve_config_scope(
        &user,
        http.tenant_scoped,
        body.data_scope.as_deref(),
        body.tenant_id.as_deref(),
        body.tenant_product_id.as_deref(),
    )?;
    let tenant_id = scope
        .tenant_id()
        .ok_or_else(|| WebError::BadRequest("tenant_required".into()))?
        .to_string();
    let existing = http
        .config
        .list_applications(&scope)
        .await
        .map_err(WebError::Internal)?
        .into_iter()
        .find(|existing| existing.id.as_str() == id);
    let config_version = existing
        .as_ref()
        .map(|existing| existing.config_version.saturating_add(1))
        .unwrap_or(1);
    let provider = forge_module_integrations_api::ProviderKey::parse(body.provider)
        .map_err(|error| WebError::BadRequest(error.to_string()))?;
    let app_type = application_type(&body.app_type)?;
    let expected_provider = match app_type {
        forge_module_integrations_api::IntegrationApplicationType::WechatOfficialAccount
        | forge_module_integrations_api::IntegrationApplicationType::WechatMiniProgram
        | forge_module_integrations_api::IntegrationApplicationType::WechatMobileApp => {
            forge_module_integrations_api::ProviderKey::wechat()
        }
        forge_module_integrations_api::IntegrationApplicationType::AlipayApplication => {
            forge_module_integrations_api::ProviderKey::alipay()
        }
    };
    if provider != expected_provider {
        return Err(WebError::BadRequest(
            "application type does not match provider".into(),
        ));
    }
    let application = forge_module_integrations_api::IntegrationApplication {
        id: forge_module_integrations_api::ApplicationId::parse(id)
            .map_err(|error| WebError::BadRequest(error.to_string()))?,
        tenant_id,
        connection_id: String::new(),
        provider,
        app_type,
        app_id: body.app_id,
        display_name: body.display_name,
        enabled: body.enabled.unwrap_or(false),
        config_version,
    };
    if let Some(existing) = &existing {
        validate_application_identity(existing, &application).map_err(WebError::Conflict)?;
    }
    let application = http
        .config
        .upsert_application(&scope, application, body.secrets.unwrap_or_default())
        .await
        .map_err(WebError::Internal)?;
    let apply_status = apply_config_change(&config_change, Some(&application.tenant_id)).await;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "integrations.payment.application",
        Some(application.id.as_str()),
        "upsert",
        existing
            .map(|record| {
                serde_json::to_value(record).map_err(|error| WebError::Internal(error.to_string()))
            })
            .transpose()?,
        Some(json!({
            "data_scope": scope.as_str(),
            "tenant_id": scope.tenant_id(),
            "tenant_product_id": scope.tenant_product_id(),
            "record": application,
            "apply_status": apply_status,
        })),
    )
    .await?;
    Ok(Json(json!({
        "data": application,
        "data_scope": scope.as_str(),
        "tenant_id": scope.tenant_id(),
        "tenant_product_id": scope.tenant_product_id(),
        "apply_status": apply_status,
    })))
}

#[derive(Deserialize)]
struct MerchantIn {
    #[serde(default)]
    data_scope: Option<String>,
    #[serde(default)]
    tenant_id: Option<String>,
    #[serde(default)]
    tenant_product_id: Option<String>,
    provider: String,
    merchant_id: String,
    display_name: String,
    enabled: Option<bool>,
    secrets: Option<BTreeMap<String, Option<String>>>,
}

async fn list_merchant_credentials(
    user: CurrentUser,
    State(http): State<IntegrationsHttpState>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.payment.access")?;
    let scope = resolve_config_scope(
        &user,
        http.tenant_scoped,
        params.get("data_scope").map(String::as_str),
        params.get("tenant_id").map(String::as_str),
        params.get("tenant_product_id").map(String::as_str),
    )?;
    let rows = http
        .config
        .list_merchants(&scope)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({
        "data": rows,
        "data_scope": scope.as_str(),
        "tenant_id": scope.tenant_id(),
        "tenant_product_id": scope.tenant_product_id(),
    })))
}

async fn put_merchant_credential(
    user: CurrentUser,
    Path(id): Path<String>,
    State(http): State<IntegrationsHttpState>,
    State(config_change): State<IntegrationConfigChangeSlot>,
    State(audit): State<SharedAudit>,
    Json(body): Json<MerchantIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.update")?;
    require_kind_write(&user, "payment")?;
    let scope = resolve_config_scope(
        &user,
        http.tenant_scoped,
        body.data_scope.as_deref(),
        body.tenant_id.as_deref(),
        body.tenant_product_id.as_deref(),
    )?;
    let tenant_id = scope
        .tenant_id()
        .ok_or_else(|| WebError::BadRequest("tenant_required".into()))?
        .to_string();
    let existing = http
        .config
        .list_merchants(&scope)
        .await
        .map_err(WebError::Internal)?
        .into_iter()
        .find(|existing| existing.id.as_str() == id);
    let config_version = existing
        .as_ref()
        .map(|existing| existing.config_version.saturating_add(1))
        .unwrap_or(1);
    let merchant = forge_module_integrations_api::MerchantCredential {
        id: forge_module_integrations_api::MerchantCredentialId::parse(id)
            .map_err(|error| WebError::BadRequest(error.to_string()))?,
        tenant_id,
        connection_id: String::new(),
        provider: forge_module_integrations_api::ProviderKey::parse(body.provider)
            .map_err(|error| WebError::BadRequest(error.to_string()))?,
        merchant_id: body.merchant_id,
        display_name: body.display_name,
        enabled: body.enabled.unwrap_or(false),
        config_version,
    };
    if let Some(existing) = &existing {
        validate_merchant_identity(existing, &merchant).map_err(WebError::Conflict)?;
    }
    let merchant = http
        .config
        .upsert_merchant(&scope, merchant, body.secrets.unwrap_or_default())
        .await
        .map_err(WebError::Internal)?;
    let apply_status = apply_config_change(&config_change, Some(&merchant.tenant_id)).await;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "integrations.payment.merchant",
        Some(merchant.id.as_str()),
        "upsert",
        existing
            .map(|record| {
                serde_json::to_value(record).map_err(|error| WebError::Internal(error.to_string()))
            })
            .transpose()?,
        Some(json!({
            "data_scope": scope.as_str(),
            "tenant_id": scope.tenant_id(),
            "tenant_product_id": scope.tenant_product_id(),
            "record": merchant,
            "apply_status": apply_status,
        })),
    )
    .await?;
    Ok(Json(json!({
        "data": merchant,
        "data_scope": scope.as_str(),
        "tenant_id": scope.tenant_id(),
        "tenant_product_id": scope.tenant_product_id(),
        "apply_status": apply_status,
    })))
}

#[derive(Deserialize)]
struct TrustKeyIn {
    provider: String,
    scope: String,
    scope_id: Option<String>,
    key_id: String,
    secret_ref: String,
    valid_from_unix: u64,
    valid_until_unix: Option<u64>,
    enabled: Option<bool>,
}

async fn put_trust_key(
    user: CurrentUser,
    Path(id): Path<String>,
    State(store): State<SharedIntegrationAdmin>,
    State(config_change): State<IntegrationConfigChangeSlot>,
    State(audit): State<SharedAudit>,
    Json(body): Json<TrustKeyIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.update")?;
    require_kind_write(&user, "payment")?;
    let scope = match body.scope.as_str() {
        "provider" => forge_module_integrations_api::TrustKeyScope::Provider,
        "application" => forge_module_integrations_api::TrustKeyScope::Application,
        "merchant" => forge_module_integrations_api::TrustKeyScope::Merchant,
        other => {
            return Err(WebError::BadRequest(format!(
                "unknown trust key scope `{other}`"
            )));
        }
    };
    let key = store
        .upsert_trust_key(forge_module_integrations_api::ProviderTrustKey {
            id: forge_module_integrations_api::TrustedKeyVersionId::parse(id)
                .map_err(|error| WebError::BadRequest(error.to_string()))?,
            provider: forge_module_integrations_api::ProviderKey::parse(body.provider)
                .map_err(|error| WebError::BadRequest(error.to_string()))?,
            scope,
            scope_id: body.scope_id,
            key_id: body.key_id,
            secret_ref: body.secret_ref,
            valid_from_unix: body.valid_from_unix,
            valid_until_unix: body.valid_until_unix,
            enabled: body.enabled.unwrap_or(false),
        })
        .await
        .map_err(WebError::Internal)?;
    let apply_status = apply_config_change(&config_change, None).await;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "integrations.payment.trust_key",
        Some(key.id.as_str()),
        "upsert",
        None,
        Some(json!({
            "record": key,
            "apply_status": apply_status,
        })),
    )
    .await?;
    Ok(Json(json!({
        "data": key,
        "apply_status": apply_status,
    })))
}

async fn list_trust_keys(
    user: CurrentUser,
    State(http): State<IntegrationsHttpState>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.payment.access")?;
    let rows = http
        .config
        .list_trust_keys(&config_tenant(&user, http.tenant_scoped)?)
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({ "data": rows })))
}

async fn apply_config_change(slot: &IntegrationConfigChangeSlot, tenant_id: Option<&str>) -> Value {
    let Some(apply) = slot.0.as_ref() else {
        return json!({ "status": "not_configured" });
    };
    match apply.apply(tenant_id).await {
        Ok(()) => json!({ "status": "applied" }),
        Err(error) => json!({
            "status": "apply_error",
            "message": error,
        }),
    }
}

#[derive(Clone)]
pub struct IntegrationsHttpState {
    pub connections: SharedConnections,
    pub apply: SharedApply,
    pub config_change: IntegrationConfigChangeSlot,
    pub audit: SharedAudit,
    pub config: SharedIntegrationAdmin,
    pub verification_policies: SharedVerificationPolicies,
    pub verification_inbox: SharedVerificationTestInbox,
    pub tenant_scoped: bool,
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
integ_from_ref!(config_change, IntegrationConfigChangeSlot);
integ_from_ref!(audit, SharedAudit);
integ_from_ref!(config, SharedIntegrationAdmin);
integ_from_ref!(verification_policies, SharedVerificationPolicies);
integ_from_ref!(verification_inbox, SharedVerificationTestInbox);

/// Protected integrations routes (state already applied).
pub fn protected_routes(state: IntegrationsHttpState) -> RouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/admin/integrations")
        .route(Method::GET, "/admin/integrations/{provider_key}")
        .route(Method::PUT, "/admin/integrations/{provider_key}")
        .route(Method::POST, "/admin/integrations/{provider_key}/disable")
        .route(Method::POST, "/admin/integrations/{provider_key}/test")
        .route(Method::GET, "/admin/integrations/verification-policies")
        .route(
            Method::PUT,
            "/admin/integrations/verification-policies/{channel}",
        )
        .route(Method::GET, "/admin/integrations/test-messages")
        .route(
            Method::POST,
            "/admin/integrations/test-messages/{id}/reveal",
        )
        .route(Method::GET, "/admin/integration-applications")
        .route(Method::PUT, "/admin/integration-applications/{id}")
        .route(Method::GET, "/admin/integration-merchant-credentials")
        .route(Method::PUT, "/admin/integration-merchant-credentials/{id}")
        .route(Method::GET, "/admin/integration-trust-keys")
        .route(Method::PUT, "/admin/integration-trust-keys/{id}");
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
        .route(
            "/admin/integrations/verification-policies",
            get(list_verification_policies),
        )
        .route(
            "/admin/integrations/verification-policies/{channel}",
            axum::routing::put(put_verification_policy),
        )
        .route(
            "/admin/integrations/test-messages",
            get(list_verification_test_messages),
        )
        .route(
            "/admin/integrations/test-messages/{id}/reveal",
            post(reveal_verification_test_message),
        )
        .route(
            "/admin/integration-applications",
            get(list_integration_applications),
        )
        .route(
            "/admin/integration-applications/{id}",
            axum::routing::put(put_integration_application),
        )
        .route(
            "/admin/integration-merchant-credentials",
            get(list_merchant_credentials),
        )
        .route(
            "/admin/integration-merchant-credentials/{id}",
            axum::routing::put(put_merchant_credential),
        )
        .route("/admin/integration-trust-keys", get(list_trust_keys))
        .route(
            "/admin/integration-trust-keys/{id}",
            axum::routing::put(put_trust_key),
        )
        .with_state(state);
    RouterContribution::new(router, catalog)
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_module_integrations_api::{
        ApplicationId, IntegrationApplication, IntegrationApplicationType, MerchantCredential,
        MerchantCredentialId, ProviderKey,
    };

    fn application(app_id: &str) -> IntegrationApplication {
        IntegrationApplication {
            id: ApplicationId::new("app_1"),
            tenant_id: "acme".into(),
            connection_id: "connection_1".into(),
            provider: ProviderKey::wechat(),
            app_type: IntegrationApplicationType::WechatMiniProgram,
            app_id: app_id.into(),
            display_name: "Application".into(),
            enabled: true,
            config_version: 1,
        }
    }

    fn merchant(merchant_id: &str) -> MerchantCredential {
        MerchantCredential {
            id: MerchantCredentialId::new("merchant_1"),
            tenant_id: "acme".into(),
            connection_id: "connection_1".into(),
            provider: ProviderKey::wechat(),
            merchant_id: merchant_id.into(),
            display_name: "Merchant".into(),
            enabled: true,
            config_version: 1,
        }
    }

    #[test]
    fn application_provider_identity_is_immutable_after_creation() {
        assert!(validate_application_identity(&application("wx_1"), &application("wx_2")).is_err());
    }

    #[test]
    fn merchant_provider_identity_is_immutable_after_creation() {
        assert!(validate_merchant_identity(&merchant("mch_1"), &merchant("mch_2")).is_err());
    }

    fn actor(binding: forge_auth::TenantBinding) -> CurrentUser {
        CurrentUser {
            session_id: "s1".into(),
            user: forge_auth::UserAccount {
                id: "u1".into(),
                username: "u1".into(),
                password: "x".into(),
                status: forge_auth::UserStatus::Active,
                permissions: vec!["*".into()],
                perm_version: 1,
                deleted: false,
                attrs: forge_kernel::core::AttrMap::new(),
                allowed_entries: vec![],
                locale: "en-US".into(),
                is_super_admin: false,
            },
            identity: forge_kernel::core::Identity::default(),
            tenant: binding,
            product_id: None,
            effective_permissions: None,
        }
    }

    fn control_actor() -> CurrentUser {
        actor(forge_auth::TenantBinding::Global)
    }

    fn tenant_actor(tenant: &str) -> CurrentUser {
        let mut user = actor(forge_auth::TenantBinding::tenant(tenant));
        user.user
            .attrs
            .insert(forge_kernel::core::TENANT_ATTR, tenant);
        user.user
            .attrs
            .insert(forge_kernel::core::TENANT_CONTEXT_ATTR, tenant);
        user
    }

    fn product_actor(tenant: &str, product_id: &str) -> CurrentUser {
        let mut user = tenant_actor(tenant);
        user.product_id = Some("commerce.suite".into());
        user.user
            .attrs
            .insert(forge_kernel::core::TENANT_PRODUCT_ATTR, product_id);
        user
    }

    fn product_actor_without_instance(tenant: &str) -> CurrentUser {
        let mut user = tenant_actor(tenant);
        user.product_id = Some("commerce.suite".into());
        user
    }

    #[test]
    fn connection_scope_rejects_missing_and_invalid_values() {
        let control = control_actor();
        assert!(matches!(
            resolve_connection_scope(&control, None, None, None).unwrap_err(),
            WebError::BadRequest(msg) if msg == "data_scope_required"
        ));
        assert!(matches!(
            resolve_connection_scope(&control, Some("global"), None, None).unwrap_err(),
            WebError::BadRequest(msg) if msg == "invalid_data_scope"
        ));
        let tenant = tenant_actor("tenant-a");
        assert!(matches!(
            resolve_connection_scope(&tenant, None, None, None).unwrap_err(),
            WebError::BadRequest(msg) if msg == "data_scope_required"
        ));
        assert!(matches!(
            resolve_connection_scope(&tenant, Some("all"), None, None).unwrap_err(),
            WebError::BadRequest(msg) if msg == "invalid_data_scope"
        ));
    }

    #[test]
    fn deployment_scope_requires_control_shell_and_no_tenant() {
        let control = control_actor();
        assert_eq!(
            resolve_connection_scope(&control, Some("deployment"), None, None).unwrap(),
            ConnectionScope::Deployment
        );
        assert!(matches!(
            resolve_connection_scope(&control, Some("deployment"), Some("tenant-a"), None)
                .unwrap_err(),
            WebError::BadRequest(msg) if msg == "deployment_takes_no_tenant"
        ));
        assert!(matches!(
            resolve_connection_scope(&control, Some("deployment"), None, Some("tp-1"))
                .unwrap_err(),
            WebError::BadRequest(msg) if msg == "deployment_takes_no_tenant_product"
        ));
        assert!(matches!(
            resolve_connection_scope(&control, Some("deployment"), Some("tenant-a"), None)
                .unwrap_err(),
            WebError::BadRequest(msg) if msg == "deployment_takes_no_tenant"
        ));
        let tenant = tenant_actor("tenant-a");
        assert!(matches!(
            resolve_connection_scope(&tenant, Some("deployment"), None, None).unwrap_err(),
            WebError::Forbidden(msg) if msg == "data_scope_forbidden"
        ));
        assert!(matches!(
            resolve_connection_scope(&tenant, Some("deployment"), Some("tenant-a"), None)
                .unwrap_err(),
            WebError::Forbidden(msg) if msg == "data_scope_forbidden"
        ));
    }

    #[test]
    fn tenant_scope_requires_tenant_binding_and_pins_session_tenant() {
        let control = control_actor();
        assert!(matches!(
            resolve_connection_scope(&control, Some("tenant"), None, None).unwrap_err(),
            WebError::Forbidden(msg) if msg == "data_scope_forbidden"
        ));
        let tenant = tenant_actor("tenant-a");
        assert_eq!(
            resolve_connection_scope(&tenant, Some("tenant"), None, None).unwrap(),
            ConnectionScope::Tenant("tenant-a".into())
        );
        assert_eq!(
            resolve_connection_scope(&tenant, Some("tenant"), Some("tenant-a"), None).unwrap(),
            ConnectionScope::Tenant("tenant-a".into())
        );
        assert!(matches!(
            resolve_connection_scope(&tenant, Some("tenant"), Some("tenant-b"), None).unwrap_err(),
            WebError::Forbidden(msg) if msg == "data_scope_forbidden"
        ));
        assert!(matches!(
            resolve_connection_scope(&tenant, Some("tenant"), None, Some("tp-1")).unwrap_err(),
            WebError::Forbidden(msg) if msg == "data_scope_forbidden"
        ));
        // A product shell is pinned to tenant_product; tenant rows are not reachable.
        let product = product_actor("tenant-a", "tp-1");
        assert!(matches!(
            resolve_connection_scope(&product, Some("tenant"), None, None).unwrap_err(),
            WebError::Forbidden(msg) if msg == "data_scope_forbidden"
        ));
    }

    #[test]
    fn tenant_product_scope_requires_product_shell_and_pinned_session_instance() {
        let tenant = tenant_actor("tenant-a");
        assert!(matches!(
            resolve_connection_scope(&tenant, Some("tenant_product"), None, None).unwrap_err(),
            WebError::Forbidden(msg) if msg == "data_scope_forbidden"
        ));
        let control = control_actor();
        assert!(matches!(
            resolve_connection_scope(&control, Some("tenant_product"), None, None).unwrap_err(),
            WebError::Forbidden(msg) if msg == "data_scope_forbidden"
        ));
        let missing = product_actor_without_instance("tenant-a");
        assert!(matches!(
            resolve_connection_scope(&missing, Some("tenant_product"), None, None).unwrap_err(),
            WebError::Forbidden(msg) if msg == "tenant_product_required"
        ));
        let product = product_actor("tenant-a", "tp-1");
        assert_eq!(
            resolve_connection_scope(&product, Some("tenant_product"), None, None).unwrap(),
            ConnectionScope::tenant_product("tenant-a", "tp-1").unwrap()
        );
        assert_eq!(
            resolve_connection_scope(
                &product,
                Some("tenant_product"),
                Some("tenant-a"),
                Some("tp-1")
            )
            .unwrap(),
            ConnectionScope::tenant_product("tenant-a", "tp-1").unwrap()
        );
        assert!(matches!(
            resolve_connection_scope(
                &product,
                Some("tenant_product"),
                Some("tenant-b"),
                None
            )
            .unwrap_err(),
            WebError::Forbidden(msg) if msg == "data_scope_forbidden"
        ));
        assert!(matches!(
            resolve_connection_scope(
                &product,
                Some("tenant_product"),
                None,
                Some("tp-2")
            )
            .unwrap_err(),
            WebError::Forbidden(msg) if msg == "data_scope_forbidden"
        ));
    }

    #[test]
    fn config_scope_pins_product_shell_and_rejects_mismatch() {
        let tenant = tenant_actor("tenant-a");
        assert_eq!(
            resolve_config_scope(&tenant, true, Some("tenant"), None, None).unwrap(),
            ConnectionScope::tenant("tenant-a").unwrap()
        );
        assert!(matches!(
            resolve_config_scope(&tenant, true, Some("tenant_product"), None, None).unwrap_err(),
            WebError::Forbidden(msg) if msg == "data_scope_forbidden"
        ));
        let product = product_actor("tenant-a", "tp-1");
        assert_eq!(
            resolve_config_scope(&product, true, None, None, None).unwrap(),
            ConnectionScope::tenant_product("tenant-a", "tp-1").unwrap()
        );
        assert_eq!(
            resolve_config_scope(
                &product,
                true,
                Some("tenant_product"),
                Some("tenant-a"),
                Some("tp-1")
            )
            .unwrap(),
            ConnectionScope::tenant_product("tenant-a", "tp-1").unwrap()
        );
        assert!(matches!(
            resolve_config_scope(&product, true, Some("tenant"), None, None).unwrap_err(),
            WebError::Forbidden(msg) if msg == "data_scope_forbidden"
        ));
        assert!(matches!(
            resolve_config_scope(&product, true, Some("tenant_product"), None, Some("tp-2"))
                .unwrap_err(),
            WebError::Forbidden(msg) if msg == "data_scope_forbidden"
        ));
        assert!(matches!(
            resolve_config_scope(&product, true, Some("bogus"), None, None).unwrap_err(),
            WebError::BadRequest(msg) if msg == "invalid_data_scope"
        ));
        let missing = product_actor_without_instance("tenant-a");
        assert!(matches!(
            resolve_config_scope(&missing, true, None, None, None).unwrap_err(),
            WebError::Forbidden(msg) if msg == "tenant_product_required"
        ));
    }
}
