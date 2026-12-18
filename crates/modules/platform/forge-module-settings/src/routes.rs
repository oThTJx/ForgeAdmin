//! Admin settings HTTP: typed list + typed update only (no generic CRUD).

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::routing::{get, put};
use axum::{Json, Router};
use forge_auth::{require_permission, CurrentUser};
use forge_contracts::settings::{SettingsScope, SettingsWriteAuthority};
use forge_auth::TenantBinding;
use forge_kernel::core::TenantId;
use forge_web_axum::{RouteCatalog, RouterContribution, WebError};
use http::Method;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::service::{SettingsContext, SettingsError, SettingsService};

#[derive(Clone)]
pub struct SettingsHttpState {
    pub service: Arc<SettingsService>,
}

/// Session-resolved settings audience. The shell pins the scope:
/// control → deployment, tenant_base → tenant, product → tenant_product.
struct Audience {
    scope: SettingsScope,
    platform: bool,
    tenant: Option<TenantId>,
    tenant_product_id: Option<String>,
}

impl Audience {
    fn context(&self) -> SettingsContext {
        SettingsContext {
            tenant_id: self.tenant.as_ref().map(|id| id.as_str().to_string()),
            tenant_product_id: self.tenant_product_id.clone(),
        }
    }
}

fn audience(user: &CurrentUser) -> Result<Audience, WebError> {
    match &user.tenant {
        TenantBinding::Global => Ok(Audience {
            scope: SettingsScope::Deployment,
            platform: true,
            tenant: None,
            tenant_product_id: None,
        }),
        TenantBinding::Tenant { tenant_id } => {
            let tenant = TenantId::new(tenant_id.clone())
                .map_err(|_| WebError::Forbidden("tenant_invalid".into()))?;
            if user.product_id.is_some() {
                let product = user
                    .tenant_product_id()
                    .map(str::to_string)
                    .filter(|id| !id.trim().is_empty())
                    .ok_or_else(|| WebError::Forbidden("tenant_product_required".into()))?;
                Ok(Audience {
                    scope: SettingsScope::TenantProduct,
                    platform: false,
                    tenant: Some(tenant),
                    tenant_product_id: Some(product),
                })
            } else {
                Ok(Audience {
                    scope: SettingsScope::Tenant,
                    platform: false,
                    tenant: Some(tenant),
                    tenant_product_id: None,
                })
            }
        }
    }
}

fn mask_entry(mut entry: crate::service::SettingsEntry) -> crate::service::SettingsEntry {
    if crate::keys::is_secret_key(&entry.key) {
        let non_empty = entry
            .value
            .as_str()
            .map(|v| !v.is_empty())
            .unwrap_or(false);
        if non_empty {
            entry.value = Value::String("***".into());
        }
    }
    entry
}

fn mask_value(key: &str, value: Value) -> Value {
    if crate::keys::is_secret_key(key) && value.as_str().is_some_and(|v| !v.is_empty()) {
        Value::String("***".into())
    } else {
        value
    }
}

fn map(error: SettingsError) -> WebError {
    match error {
        SettingsError::UnknownKey(_)
        | SettingsError::DuplicateKey(_)
        | SettingsError::InvalidKey(_)
        | SettingsError::TypeMismatch { .. } => WebError::BadRequest(error.to_string()),
        SettingsError::ScopeMismatch { .. }
        | SettingsError::TenantRequired { .. }
        | SettingsError::TenantNotAllowed { .. }
        | SettingsError::TenantProductRequired { .. }
        | SettingsError::TenantProductNotAllowed { .. } => WebError::Forbidden(error.to_string()),
        SettingsError::Storage(message) => {
            tracing::error!(error = %message, "settings storage failure");
            WebError::Internal("settings storage error".into())
        }
    }
}

async fn list_settings(
    user: CurrentUser,
    State(state): State<SettingsHttpState>,
) -> Result<Json<Value>, WebError> {
    require_permission(&user, "settings.access")
        .or_else(|_| require_permission(&user, "settings.deployment.access"))?;
    let audience = audience(&user)?;
    let entries: Vec<_> = state
        .service
        .list(&audience.context())
        .await
        .map_err(map)?
        .into_iter()
        .filter(|entry| entry.scope == audience.scope.as_str())
        .map(mask_entry)
        .collect();
    let revision = state.service.revision().await.map_err(map)?;
    Ok(Json(json!({
        "data": entries,
        "revision": revision,
        "scope": audience.scope.as_str(),
        "tenant": audience.tenant.as_ref().map(TenantId::as_str),
        "tenant_product_id": audience.tenant_product_id,
    })))
}

#[derive(Debug, Deserialize)]
struct SettingsUpdateBody {
    value: Value,
    #[serde(default)]
    remark: Option<String>,
}

async fn update_setting(
    user: CurrentUser,
    State(state): State<SettingsHttpState>,
    Path(key): Path<String>,
    headers: axum::http::HeaderMap,
    Json(body): Json<SettingsUpdateBody>,
) -> Result<Json<Value>, WebError> {
    let definition = state.service.key(&key).map_err(map)?;
    let audience = audience(&user)?;
    if definition.scope != audience.scope {
        return Err(WebError::Forbidden(format!(
            "settings key `{key}` is {}-scoped; current shell is {}",
            definition.scope.as_str(),
            audience.scope.as_str()
        )));
    }
    match definition.scope {
        SettingsScope::Deployment => {
            if !audience.platform {
                return Err(WebError::Forbidden(
                    "deployment settings are platform-managed".into(),
                ));
            }
            require_permission(&user, "settings.deployment.access")?;
            require_permission(&user, "settings.deployment.write")?;
        }
        SettingsScope::Tenant => {
            require_permission(&user, "settings.tenant.write")?;
        }
        SettingsScope::TenantProduct => {
            require_permission(&user, "settings.product.write")?;
        }
    }
    // Channel credentials are deployment secrets: when approvals are enabled a
    // second operator must have approved exactly this key.
    if key.starts_with("system_channel.") {
        let approval_id = headers
            .get("x-forge-approval-id")
            .and_then(|value| value.to_str().ok());
        forge_admin_runtime::approvals::require_approval(
            "system_channel.write",
            &key,
            approval_id,
        )?;
    }
    let (entry, revision) = state
        .service
        .update(
            &key,
            match definition.scope {
                SettingsScope::Deployment => SettingsWriteAuthority::Deployment,
                SettingsScope::Tenant => SettingsWriteAuthority::Tenant,
                SettingsScope::TenantProduct => SettingsWriteAuthority::TenantProduct,
            },
            &audience.context(),
            body.value,
            body.remark,
            Some(&user.user.id),
        )
        .await
        .map_err(map)?;
    let mut entry = mask_entry(entry);
    entry.value = mask_value(&key, entry.value.clone());
    Ok(Json(json!({ "data": entry, "revision": revision })))
}

pub fn protected_routes(state: SettingsHttpState) -> RouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/admin/settings")
        .route(Method::PUT, "/admin/settings/{key}");
    let router = Router::new()
        .route("/admin/settings", get(list_settings))
        .route("/admin/settings/{key}", put(update_setting))
        .with_state(state);
    RouterContribution::new(router, catalog)
}
