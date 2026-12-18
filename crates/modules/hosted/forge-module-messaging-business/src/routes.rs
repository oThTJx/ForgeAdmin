//! Business messaging connection config HTTP surface (explicit data scope).

use crate::{
    BusinessConfigScope, BusinessConfigStore, BusinessMessageConfig, PERMISSION_CODES,
};
use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use forge_auth::{require_permission, CurrentUser, TenantBinding};
use forge_web_axum::{RouteCatalog, RouterContribution, WebError};
use http::Method;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

#[derive(Clone)]
pub struct BusinessHttpState {
    pub store: Arc<dyn BusinessConfigStore>,
}

fn parse_scope(raw: &str) -> Result<BusinessConfigScope, WebError> {
    match raw {
        "deployment" => Ok(BusinessConfigScope::Deployment),
        "tenant" => Ok(BusinessConfigScope::Tenant),
        "tenant_product" => Ok(BusinessConfigScope::TenantProduct),
        _ => Err(WebError::BadRequest("invalid_data_scope".into())),
    }
}

/// Session shell pins the scope:
/// control → deployment, tenant_base → tenant, product → tenant_product.
fn actor_scope(
    user: &CurrentUser,
) -> Result<(BusinessConfigScope, Option<String>, Option<String>), WebError> {
    match &user.tenant {
        TenantBinding::Global => Ok((BusinessConfigScope::Deployment, None, None)),
        TenantBinding::Tenant { tenant_id } => {
            let tenant = forge_kernel::core::validate_tenant_id(tenant_id)
                .map_err(|_| WebError::Forbidden("tenant_invalid".into()))?;
            if user.product_id.is_some() {
                let product = user
                    .tenant_product_id()
                    .map(str::trim)
                    .filter(|id| !id.is_empty())
                    .ok_or_else(|| WebError::Forbidden("tenant_product_required".into()))?;
                Ok((
                    BusinessConfigScope::TenantProduct,
                    Some(tenant),
                    Some(product.to_string()),
                ))
            } else {
                Ok((BusinessConfigScope::Tenant, Some(tenant), None))
            }
        }
    }
}

fn authorize_scope(
    user: &CurrentUser,
    requested_scope: &str,
    requested_tenant: Option<&str>,
    requested_tenant_product: Option<&str>,
) -> Result<(BusinessConfigScope, Option<String>, Option<String>), WebError> {
    let scope = parse_scope(requested_scope)?;
    let (actor_scope, actor_tenant, actor_tenant_product) = actor_scope(user)?;
    if scope != actor_scope {
        return Err(WebError::Forbidden("data_scope_forbidden".into()));
    }
    match scope {
        BusinessConfigScope::Deployment => {
            if requested_tenant.is_some() {
                return Err(WebError::BadRequest("deployment_takes_no_tenant".into()));
            }
            if requested_tenant_product.is_some() {
                return Err(WebError::BadRequest(
                    "deployment_takes_no_tenant_product".into(),
                ));
            }
            Ok((scope, None, None))
        }
        BusinessConfigScope::Tenant => {
            if let Some(tenant) = requested_tenant {
                if Some(tenant) != actor_tenant.as_deref() {
                    return Err(WebError::Forbidden("data_scope_forbidden".into()));
                }
            }
            if let Some(product) = requested_tenant_product {
                if product != actor_tenant_product.as_deref().unwrap_or("") {
                    return Err(WebError::Forbidden("data_scope_forbidden".into()));
                }
            }
            Ok((scope, actor_tenant, None))
        }
        BusinessConfigScope::TenantProduct => {
            if let Some(tenant) = requested_tenant {
                if Some(tenant) != actor_tenant.as_deref() {
                    return Err(WebError::Forbidden("data_scope_forbidden".into()));
                }
            }
            if let Some(product) = requested_tenant_product {
                if Some(product) != actor_tenant_product.as_deref() {
                    return Err(WebError::Forbidden("data_scope_forbidden".into()));
                }
            }
            Ok((scope, actor_tenant, actor_tenant_product))
        }
    }
}

/// Module-owned permission required for a scoped read or config write.
///
/// `tenant_product` reuses the tenant business capability permissions since it
/// is the same business capability page scoped to a product instance.
pub fn permission_for(scope: BusinessConfigScope, write: bool) -> &'static str {
    let code = match (scope, write) {
        (BusinessConfigScope::Deployment, false) => "messaging.business.deployment.access",
        (BusinessConfigScope::Deployment, true) => "messaging.business.deployment.manage",
        (BusinessConfigScope::Tenant | BusinessConfigScope::TenantProduct, false) => {
            "messaging.business.access"
        }
        (BusinessConfigScope::Tenant | BusinessConfigScope::TenantProduct, true) => {
            "messaging.business.manage"
        }
    };
    debug_assert!(PERMISSION_CODES.contains(&code));
    code
}

async fn list_configs(
    user: CurrentUser,
    State(state): State<BusinessHttpState>,
    axum::extract::Query(params): axum::extract::Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    let scope_raw = params
        .get("data_scope")
        .or_else(|| params.get("scope"))
        .map(String::as_str)
        .ok_or_else(|| WebError::BadRequest("data_scope_required".into()))?;
    let (scope, tenant, tenant_product) = authorize_scope(
        &user,
        scope_raw,
        params.get("tenant_id").map(String::as_str),
        params.get("tenant_product_id").map(String::as_str),
    )?;
    require_permission(&user, permission_for(scope, false))?;
    let rows = state
        .store
        .list(scope, tenant.as_deref(), tenant_product.as_deref())
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({
        "data": rows,
        "data_scope": scope.as_str(),
        "tenant_id": tenant,
        "tenant_product_id": tenant_product,
    })))
}

#[derive(Clone, Deserialize)]
struct UpsertBody {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    data_scope: Option<String>,
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    tenant_id: Option<String>,
    #[serde(default)]
    tenant_product_id: Option<String>,
    kind: String,
    provider_key: String,
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    config_json: Value,
}

async fn upsert_config(
    user: CurrentUser,
    State(state): State<BusinessHttpState>,
    Json(body): Json<UpsertBody>,
) -> Result<Json<Value>, WebError> {
    let scope_raw = body
        .data_scope
        .as_deref()
        .or(body.scope.as_deref())
        .ok_or_else(|| WebError::BadRequest("data_scope_required".into()))?;
    let (scope, tenant, tenant_product) = authorize_scope(
        &user,
        scope_raw,
        body.tenant_id.as_deref(),
        body.tenant_product_id.as_deref(),
    )?;
    require_permission(&user, permission_for(scope, true))?;
    if body.kind.trim().is_empty() || body.provider_key.trim().is_empty() {
        return Err(WebError::BadRequest("kind_and_provider_required".into()));
    }
    let config = BusinessMessageConfig {
        id: body.id.unwrap_or_else(|| {
            format!(
                "mb-{}",
                &uuid::Uuid::new_v4().simple().to_string()[..12]
            )
        }),
        data_scope: scope,
        tenant_id: tenant.clone(),
        tenant_product_id: tenant_product.clone(),
        kind: body.kind.trim().to_string(),
        provider_key: body.provider_key.trim().to_string(),
        enabled: body.enabled,
        config_json: if body.config_json.is_null() {
            json!({})
        } else {
            body.config_json
        },
    };
    config.validate_scope().map_err(WebError::BadRequest)?;
    let saved = state
        .store
        .upsert(config)
        .await
        .map_err(|err| WebError::BadRequest(err))?;
    Ok(Json(json!({
        "data": saved,
        "data_scope": scope.as_str(),
        "tenant_id": tenant,
        "tenant_product_id": tenant_product,
    })))
}

async fn delete_config(
    user: CurrentUser,
    State(state): State<BusinessHttpState>,
    axum::extract::Path((kind, provider_key)): axum::extract::Path<(String, String)>,
    axum::extract::Query(params): axum::extract::Query<std::collections::BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    let scope_raw = params
        .get("data_scope")
        .or_else(|| params.get("scope"))
        .map(String::as_str)
        .ok_or_else(|| WebError::BadRequest("data_scope_required".into()))?;
    let (scope, tenant, tenant_product) = authorize_scope(
        &user,
        scope_raw,
        params.get("tenant_id").map(String::as_str),
        params.get("tenant_product_id").map(String::as_str),
    )?;
    require_permission(&user, permission_for(scope, true))?;
    let removed = state
        .store
        .delete(
            scope,
            tenant.as_deref(),
            tenant_product.as_deref(),
            &kind,
            &provider_key,
        )
        .await
        .map_err(WebError::Internal)?;
    Ok(Json(json!({
        "ok": removed,
        "data_scope": scope.as_str(),
        "tenant_id": tenant,
        "tenant_product_id": tenant_product,
    })))
}

pub fn protected_routes(state: BusinessHttpState) -> RouterContribution {
    let catalog = RouteCatalog::new()
        .route(Method::GET, "/admin/messaging-business/config")
        .route(Method::PUT, "/admin/messaging-business/config")
        .route(
            Method::DELETE,
            "/admin/messaging-business/config/{kind}/{provider_key}",
        );
    let router = Router::new()
        .route(
            "/admin/messaging-business/config",
            get(list_configs).put(upsert_config),
        )
        .route(
            "/admin/messaging-business/config/{kind}/{provider_key}",
            axum::routing::delete(delete_config),
        )
        .with_state(state);
    RouterContribution::new(router, catalog)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MemoryBusinessConfigStore, PERMISSION_CODES};
    use axum::extract::Query;
    use forge_auth::{UserAccount, UserStatus};
    use forge_kernel::core::{AttrMap, Identity, TENANT_PRODUCT_ATTR};
    use std::collections::BTreeMap;

    fn user(perms: &[&str], tenant: TenantBinding) -> CurrentUser {
        CurrentUser {
            session_id: "s1".into(),
            user: UserAccount {
                id: "u1".into(),
                username: "admin".into(),
                password: String::new(),
                status: UserStatus::Active,
                permissions: perms.iter().map(|code| (*code).to_string()).collect(),
                perm_version: 1,
                deleted: false,
                attrs: AttrMap::new(),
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
            tenant,
            product_id: None,
            effective_permissions: None,
        }
    }

    fn product_user(perms: &[&str], tenant: &str, tenant_product_id: Option<&str>) -> CurrentUser {
        let mut principal = user(perms, TenantBinding::tenant(tenant));
        principal.product_id = Some("commerce.suite".into());
        if let Some(id) = tenant_product_id {
            principal
                .user
                .attrs
                .insert(TENANT_PRODUCT_ATTR, id);
        }
        principal
    }

    fn state() -> BusinessHttpState {
        BusinessHttpState {
            store: MemoryBusinessConfigStore::shared(),
        }
    }

    #[test]
    fn scope_permission_codes_are_module_owned_and_published() {
        assert_eq!(
            permission_for(BusinessConfigScope::Deployment, false),
            "messaging.business.deployment.access"
        );
        assert_eq!(
            permission_for(BusinessConfigScope::Deployment, true),
            "messaging.business.deployment.manage"
        );
        assert_eq!(
            permission_for(BusinessConfigScope::Tenant, false),
            "messaging.business.access"
        );
        assert_eq!(
            permission_for(BusinessConfigScope::Tenant, true),
            "messaging.business.manage"
        );
        assert_eq!(
            permission_for(BusinessConfigScope::TenantProduct, false),
            "messaging.business.access"
        );
        assert_eq!(
            permission_for(BusinessConfigScope::TenantProduct, true),
            "messaging.business.manage"
        );
        for code in [
            permission_for(BusinessConfigScope::Deployment, false),
            permission_for(BusinessConfigScope::Deployment, true),
            permission_for(BusinessConfigScope::Tenant, false),
            permission_for(BusinessConfigScope::Tenant, true),
            permission_for(BusinessConfigScope::TenantProduct, false),
            permission_for(BusinessConfigScope::TenantProduct, true),
        ] {
            assert!(PERMISSION_CODES.contains(&code));
            assert!(!code.starts_with("messaging.campaign."));
        }
    }

    #[test]
    fn explicit_scope_required_and_cross_domain_rejected() {
        let global = user(
            &["messaging.business.deployment.access"],
            TenantBinding::Global,
        );
        assert!(matches!(
            authorize_scope(&global, "deployment", None, None),
            Ok((BusinessConfigScope::Deployment, None, None))
        ));
        assert!(matches!(
            authorize_scope(&global, "tenant", None, None),
            Err(WebError::Forbidden(_))
        ));
        assert!(matches!(
            authorize_scope(&global, "bogus", None, None),
            Err(WebError::BadRequest(_))
        ));

        let tenant = user(&["messaging.business.access"], TenantBinding::tenant("acme"));
        assert!(matches!(
            authorize_scope(&tenant, "tenant", None, None),
            Ok((BusinessConfigScope::Tenant, Some(ref id), None)) if id == "acme"
        ));
        assert!(matches!(
            authorize_scope(&tenant, "deployment", None, None),
            Err(WebError::Forbidden(_))
        ));
        assert!(matches!(
            authorize_scope(&tenant, "tenant", Some("other"), None),
            Err(WebError::Forbidden(_))
        ));
        assert!(matches!(
            authorize_scope(&tenant, "tenant_product", None, None),
            Err(WebError::Forbidden(_))
        ));
        assert!(matches!(
            authorize_scope(&global, "deployment", Some("acme"), None),
            Err(WebError::BadRequest(_))
        ));

        let product = product_user(&["messaging.business.access"], "acme", Some("tp-1"));
        assert!(matches!(
            authorize_scope(&product, "tenant_product", None, None),
            Ok((BusinessConfigScope::TenantProduct, Some(ref id), Some(ref tp))) if id == "acme" && tp == "tp-1"
        ));
        assert!(matches!(
            authorize_scope(&product, "tenant", None, None),
            Err(WebError::Forbidden(_))
        ));
        assert!(matches!(
            authorize_scope(&product, "tenant_product", Some("acme"), Some("tp-1")),
            Ok((BusinessConfigScope::TenantProduct, _, _))
        ));
        assert!(matches!(
            authorize_scope(&product, "tenant_product", None, Some("tp-2")),
            Err(WebError::Forbidden(_))
        ));
        assert!(matches!(
            authorize_scope(&product, "tenant_product", Some("other"), None),
            Err(WebError::Forbidden(_))
        ));
        let missing = product_user(&["messaging.business.access"], "acme", None);
        assert!(matches!(
            authorize_scope(&missing, "tenant_product", None, None),
            Err(WebError::Forbidden(_))
        ));
    }

    #[tokio::test]
    async fn missing_scope_and_core_permission_fail_closed() {
        let state = state();
        let tenant = user(&["messaging.campaign.read"], TenantBinding::tenant("acme"));
        let err = list_configs(
            tenant.clone(),
            State(state.clone()),
            Query(BTreeMap::new()),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, WebError::BadRequest(_)));

        let mut params = BTreeMap::new();
        params.insert("data_scope".to_string(), "tenant".to_string());
        let err = list_configs(tenant, State(state), Query(params))
            .await
            .unwrap_err();
        assert!(matches!(err, WebError::Forbidden(_)));
    }

    #[tokio::test]
    async fn deployment_and_tenant_configs_are_isolated_without_fallback() {
        let state = state();
        let global = user(
            &[
                "messaging.business.deployment.access",
                "messaging.business.deployment.manage",
            ],
            TenantBinding::Global,
        );
        let acme = user(
            &["messaging.business.access", "messaging.business.manage"],
            TenantBinding::tenant("acme"),
        );

        let saved = upsert_config(
            global.clone(),
            State(state.clone()),
            Json(UpsertBody {
                id: Some("cfg-deploy".into()),
                data_scope: Some("deployment".into()),
                scope: None,
                tenant_id: None,
                tenant_product_id: None,
                kind: "sms".into(),
                provider_key: "aliyun".into(),
                enabled: true,
                config_json: json!({"region": "cn-hangzhou"}),
            }),
        )
        .await
        .unwrap();
        assert_eq!(saved.0["data"]["data_scope"], "deployment");
        assert!(saved.0["data"]["tenant_id"].is_null());
        assert!(saved.0["data"]["tenant_product_id"].is_null());

        let saved = upsert_config(
            acme.clone(),
            State(state.clone()),
            Json(UpsertBody {
                id: Some("cfg-acme".into()),
                data_scope: Some("tenant".into()),
                scope: None,
                tenant_id: Some("acme".into()),
                tenant_product_id: None,
                kind: "sms".into(),
                provider_key: "aliyun".into(),
                enabled: true,
                config_json: json!({}),
            }),
        )
        .await
        .unwrap();
        assert_eq!(saved.0["data"]["data_scope"], "tenant");
        assert_eq!(saved.0["data"]["tenant_id"], "acme");
        assert!(saved.0["data"]["tenant_product_id"].is_null());

        let mut deployment_params = BTreeMap::new();
        deployment_params.insert("data_scope".to_string(), "deployment".to_string());
        let deployment = list_configs(
            global.clone(),
            State(state.clone()),
            Query(deployment_params),
        )
        .await
        .unwrap();
        let rows = deployment.0["data"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], "cfg-deploy");

        let mut tenant_params = BTreeMap::new();
        tenant_params.insert("data_scope".to_string(), "tenant".to_string());
        let tenant = list_configs(
            acme.clone(),
            State(state.clone()),
            Query(tenant_params.clone()),
        )
        .await
        .unwrap();
        let rows = tenant.0["data"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], "cfg-acme");

        let other = user(
            &["messaging.business.access"],
            TenantBinding::tenant("globex"),
        );
        let other_rows = list_configs(other, State(state.clone()), Query(tenant_params))
            .await
            .unwrap();
        assert_eq!(other_rows.0["data"].as_array().unwrap().len(), 0);

        let err = upsert_config(
            acme,
            State(state),
            Json(UpsertBody {
                id: None,
                data_scope: Some("deployment".into()),
                scope: None,
                tenant_id: None,
                tenant_product_id: None,
                kind: "sms".into(),
                provider_key: "tencent".into(),
                enabled: true,
                config_json: json!({}),
            }),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, WebError::Forbidden(_)));
    }

    #[tokio::test]
    async fn tenant_product_configs_are_isolated_per_instance_and_pinned() {
        let state = state();
        let product_a = product_user(
            &["messaging.business.access", "messaging.business.manage"],
            "acme",
            Some("tp-a"),
        );
        let product_b = product_user(
            &["messaging.business.access", "messaging.business.manage"],
            "acme",
            Some("tp-b"),
        );
        let tenant = user(
            &["messaging.business.access", "messaging.business.manage"],
            TenantBinding::tenant("acme"),
        );

        let saved = upsert_config(
            product_a.clone(),
            State(state.clone()),
            Json(UpsertBody {
                id: Some("cfg-tp-a".into()),
                data_scope: Some("tenant_product".into()),
                scope: None,
                tenant_id: None,
                tenant_product_id: None,
                kind: "sms".into(),
                provider_key: "aliyun".into(),
                enabled: true,
                config_json: json!({}),
            }),
        )
        .await
        .unwrap();
        assert_eq!(saved.0["data"]["data_scope"], "tenant_product");
        assert_eq!(saved.0["data"]["tenant_id"], "acme");
        assert_eq!(saved.0["data"]["tenant_product_id"], "tp-a");
        assert_eq!(saved.0["tenant_product_id"], "tp-a");

        let mut product_params = BTreeMap::new();
        product_params.insert("data_scope".to_string(), "tenant_product".to_string());
        let listed = list_configs(
            product_a.clone(),
            State(state.clone()),
            Query(product_params.clone()),
        )
        .await
        .unwrap();
        let rows = listed.0["data"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], "cfg-tp-a");
        assert_eq!(listed.0["tenant_product_id"], "tp-a");

        // Sibling product instance sees nothing (no fallback to tenant/deployment).
        let sibling = list_configs(
            product_b.clone(),
            State(state.clone()),
            Query(product_params.clone()),
        )
        .await
        .unwrap();
        assert_eq!(sibling.0["data"].as_array().unwrap().len(), 0);

        // Mismatched pinned instance ids are forbidden; tenant_base cannot ask
        // for tenant_product and product shells cannot ask for tenant rows.
        let mut pinned = UpsertBody {
            id: None,
            data_scope: Some("tenant_product".into()),
            scope: None,
            tenant_id: None,
            tenant_product_id: Some("tp-b".into()),
            kind: "sms".into(),
            provider_key: "tencent".into(),
            enabled: true,
            config_json: json!({}),
        };
        let err = upsert_config(product_a.clone(), State(state.clone()), Json(pinned.clone()))
            .await
            .unwrap_err();
        assert!(matches!(err, WebError::Forbidden(_)));
        pinned.tenant_product_id = None;

        let mut tenant_params = BTreeMap::new();
        tenant_params.insert("data_scope".to_string(), "tenant".to_string());
        // Tenant-base sees no tenant_product rows, and cannot ask for that scope.
        let tenant_rows = list_configs(
            tenant.clone(),
            State(state.clone()),
            Query(tenant_params.clone()),
        )
        .await
        .unwrap();
        assert_eq!(tenant_rows.0["data"].as_array().unwrap().len(), 0);
        let err = list_configs(
            tenant,
            State(state.clone()),
            Query(product_params.clone()),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, WebError::Forbidden(_)));
        let err = list_configs(
            product_a.clone(),
            State(state.clone()),
            Query(tenant_params),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, WebError::Forbidden(_)));

        let err = upsert_config(
            product_a.clone(),
            State(state.clone()),
            Json(UpsertBody {
                data_scope: Some("tenant_product".into()),
                scope: None,
                tenant_id: Some("globex".into()),
                tenant_product_id: None,
                kind: "sms".into(),
                provider_key: "tencent".into(),
                enabled: true,
                config_json: json!({}),
                id: None,
            }),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, WebError::Forbidden(_)));

        // Deleting in product B does not touch product A's row.
        let mut delete_params = BTreeMap::new();
        delete_params.insert("data_scope".to_string(), "tenant_product".to_string());
        let removed = delete_config(
            product_b,
            State(state.clone()),
            axum::extract::Path(("sms".into(), "aliyun".into())),
            Query(delete_params),
        )
        .await
        .unwrap();
        assert_eq!(removed.0["ok"], false);
        let still_there = list_configs(product_a, State(state), Query(product_params))
            .await
            .unwrap();
        assert_eq!(still_there.0["data"].as_array().unwrap().len(), 1);
    }
}
