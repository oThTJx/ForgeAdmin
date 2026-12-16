//! Admin settings HTTP: typed list + typed update only (no generic CRUD).

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::routing::{get, put};
use axum::{Json, Router};
use forge_auth::{require_permission, CurrentUser};
use forge_contracts::settings::{SettingsScope, SettingsWriteAuthority};
use forge_kernel::core::{attrs_tenant, attrs_tenant_context, permissions_grant, TenantId};
use forge_web_axum::{RouteCatalog, RouterContribution, WebError};
use http::Method;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::service::{SettingsError, SettingsService};

#[derive(Clone)]
pub struct SettingsHttpState {
    pub service: Arc<SettingsService>,
}

/// Session-resolved settings audience: platform operators may target one
/// tenant context; tenant users are pinned to their own tenant.
struct Audience {
    platform: bool,
    tenant: Option<TenantId>,
}

fn audience(user: &CurrentUser) -> Result<Audience, WebError> {
    let platform = permissions_grant(user.user.permissions.iter().map(String::as_str), "*");
    let tenant = if platform {
        attrs_tenant_context(&user.user.attrs)
            .map(TenantId::new)
            .transpose()
            .map_err(|_| WebError::Forbidden("tenant_invalid".into()))?
    } else {
        let raw = attrs_tenant(&user.user.attrs)
            .ok_or_else(|| WebError::Forbidden("tenant_required".into()))?;
        Some(TenantId::new(raw).map_err(|_| WebError::Forbidden("tenant_invalid".into()))?)
    };
    Ok(Audience { platform, tenant })
}

fn map(error: SettingsError) -> WebError {
    match error {
        SettingsError::UnknownKey(_)
        | SettingsError::DuplicateKey(_)
        | SettingsError::InvalidKey(_)
        | SettingsError::TypeMismatch { .. } => WebError::BadRequest(error.to_string()),
        SettingsError::ScopeMismatch { .. }
        | SettingsError::TenantRequired { .. }
        | SettingsError::TenantNotAllowed { .. } => WebError::Forbidden(error.to_string()),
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
    require_permission(&user, "settings.access")?;
    let audience = audience(&user)?;
    let entries = state
        .service
        .list(audience.tenant.as_ref())
        .await
        .map_err(map)?;
    let revision = state.service.revision().await.map_err(map)?;
    Ok(Json(json!({
        "data": entries,
        "revision": revision,
        "tenant": audience.tenant.as_ref().map(TenantId::as_str),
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
    Json(body): Json<SettingsUpdateBody>,
) -> Result<Json<Value>, WebError> {
    let definition = state.service.key(&key).map_err(map)?;
    let audience = audience(&user)?;
    // Target scope follows the registered key and the session binding: a
    // deployment-scoped key is platform-only; a tenant-scoped key is written as
    // the platform deployment default when the operator has no tenant context,
    // otherwise as that tenant's override.
    let target = match definition.scope {
        SettingsScope::Deployment => SettingsScope::Deployment,
        SettingsScope::Tenant => {
            if audience.platform && audience.tenant.is_none() {
                SettingsScope::Deployment
            } else {
                SettingsScope::Tenant
            }
        }
    };
    let (authority, tenant) = match target {
        SettingsScope::Deployment => {
            if !audience.platform {
                return Err(WebError::Forbidden(
                    "deployment settings are platform-managed".into(),
                ));
            }
            require_permission(&user, "settings.deployment.write")?;
            (SettingsWriteAuthority::Deployment, None)
        }
        SettingsScope::Tenant => {
            require_permission(&user, "settings.tenant.write")?;
            let tenant = audience
                .tenant
                .clone()
                .ok_or_else(|| WebError::Forbidden("tenant_required".into()))?;
            (SettingsWriteAuthority::Tenant, Some(tenant))
        }
    };
    let (entry, revision) = state
        .service
        .update(
            &key,
            authority,
            tenant.as_ref(),
            body.value,
            body.remark,
            Some(&user.user.id),
        )
        .await
        .map_err(map)?;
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
