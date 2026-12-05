//! Admin HTTP surface for integration connections.

use crate::catalog::{self, catalog_json};
use crate::vault::{ConnectionRow, ConnectionStore};
use crate::SharedApply;
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::CurrentUser;
use forge_kernel::core::permissions_grant;
use forge_web::{HandlerFn, HandlerFnBody, Inject, Json, Path, Router, WebError};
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
        "secrets_configured": row.secret_fields,
    })
}

async fn list_catalog(
    user: CurrentUser,
    Inject(store): Inject<SharedConnections>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.access")?;
    let rows = store.list().await.map_err(WebError::Internal)?;
    let by_key: BTreeMap<_, _> = rows.into_iter().map(|r| (r.provider_key.clone(), r)).collect();
    let providers: Vec<Value> = catalog::catalog()
        .iter()
        .map(|def| {
            let conn = by_key.get(def.provider_key).map(mask_row);
            json!({
                "provider_key": def.provider_key,
                "kind": def.kind,
                "title": { "zh-CN": def.title_zh, "en-US": def.title_en },
                "secret_fields": def.secret_fields,
                "config_fields": def.config_fields,
                "connection": conn,
            })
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
    Inject(store): Inject<SharedConnections>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.access")?;
    let def = catalog::find(&provider_key).ok_or(WebError::NotFound)?;
    let conn = store
        .get(&provider_key)
        .await
        .map_err(WebError::Internal)?
        .map(|r| mask_row(&r));
    Ok(Json(json!({
        "provider_key": def.provider_key,
        "kind": def.kind,
        "title": { "zh-CN": def.title_zh, "en-US": def.title_en },
        "secret_fields": def.secret_fields,
        "config_fields": def.config_fields,
        "connection": conn,
    })))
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
    Inject(store): Inject<SharedConnections>,
    Inject(apply): Inject<SharedApply>,
    Inject(audit): Inject<SharedAudit>,
    Json(body): Json<UpsertIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.update")?;
    let def = catalog::find(&provider_key).ok_or(WebError::NotFound)?;
    let before = store
        .get(&provider_key)
        .await
        .map_err(WebError::Internal)?
        .map(|r| mask_row(&r));
    let enabled = body.enabled.unwrap_or(true);
    let config = body.config.unwrap_or_else(|| json!({}));
    let secrets = body.secrets.unwrap_or_default();
    for key in secrets.keys() {
        if !def.secret_fields.iter().any(|f| f == key) {
            return Err(WebError::BadRequest(format!("unknown secret field `{key}`")));
        }
    }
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
    apply
        .after_save(&provider_key)
        .await
        .map_err(WebError::Internal)?;
    let after = mask_row(&row);
    append_audit(
        &**audit,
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
    Ok(Json(mask_row(&row)))
}

async fn disable_one(
    user: CurrentUser,
    Path(provider_key): Path<String>,
    Inject(store): Inject<SharedConnections>,
    Inject(apply): Inject<SharedApply>,
    Inject(audit): Inject<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.update")?;
    let before = store
        .get(&provider_key)
        .await
        .map_err(WebError::Internal)?
        .map(|r| mask_row(&r));
    store
        .set_enabled(&provider_key, false)
        .await
        .map_err(WebError::Internal)?;
    apply
        .after_save(&provider_key)
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &**audit,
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

#[derive(Deserialize)]
struct TestIn {
    /// Optional target for send_test (email/SMS).
    target: Option<String>,
}

async fn test_one(
    user: CurrentUser,
    Path(provider_key): Path<String>,
    Inject(store): Inject<SharedConnections>,
    Inject(apply): Inject<SharedApply>,
    Json(body): Json<TestIn>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "integrations.update")?;
    let _ = catalog::find(&provider_key).ok_or(WebError::NotFound)?;
    let row = store
        .get(&provider_key)
        .await
        .map_err(WebError::Internal)?
        .ok_or_else(|| WebError::BadRequest("save connection before testing".into()))?;

    let (ok, err) = if !row.enabled {
        (false, Some("provider disabled".into()))
    } else {
        match apply.probe(&provider_key, body.target.as_deref()).await {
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
        "target": body.target,
        "error": err,
    })))
}

pub(crate) fn protected_routes() -> Router {
    Router::new()
        .get(
            "/admin/integrations",
            HandlerFn::new(list_catalog),
        )
        .get(
            "/admin/integrations/{provider_key}",
            HandlerFn::new(get_one),
        )
        .put(
            "/admin/integrations/{provider_key}",
            HandlerFnBody::new(put_one),
        )
        .post(
            "/admin/integrations/{provider_key}/disable",
            HandlerFn::new(disable_one),
        )
        .post(
            "/admin/integrations/{provider_key}/test",
            HandlerFnBody::new(test_one),
        )
}
