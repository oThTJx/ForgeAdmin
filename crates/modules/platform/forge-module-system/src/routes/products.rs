//! Runtime product catalog (ADR-030 §4.5).
//!
//! `products.toml` seeds an empty store at boot; afterwards the database is the
//! authority. Edits narrow app entitlements and optional shell packs.

use super::tenants::require_platform_console;
use super::*;
use crate::app_catalog::SharedAppCatalog;
use crate::product_catalog::{Product, SharedProductRegistry};
use forge_admin_runtime::{append_audit, SharedAudit};
use crate::tenant::SharedTenantScope;
use std::collections::BTreeSet;
use axum::extract::{Path, State};
use axum::Json;

pub(crate) async fn list_products(
    user: CurrentUser,
    State(products): State<SharedProductRegistry>,
) -> Result<Json<Value>, WebError> {
    require_any_perm(&user, &["system.product.access", "system.tenant.access"])?;
    require_platform_console(&user)?;
    let catalog = products.snapshot();
    Ok(Json(json!({ "data": catalog.entries() })))
}

pub(crate) async fn product_options(
    user: CurrentUser,
    State(products): State<SharedProductRegistry>,
) -> Result<Json<Value>, WebError> {
    require_any_perm(&user, &["system.product.access", "system.tenant.access"])?;
    require_platform_console(&user)?;
    let mut apps = Vec::new();
    for entry in products.apps().entries() {
        if entry.platform {
            continue;
        }
        let packs = products
            .shell_index()
            .get(&entry.app_key)
            .map(|view| {
                view.packs
                    .iter()
                    .map(|pack| {
                        json!({
                            "id": pack.pack_id,
                            "title": pack.title,
                            "required": pack.required,
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        apps.push(json!({
            "app_key": entry.app_key,
            "title": entry.title,
            "packs": packs,
        }));
    }
    let features: Vec<Value> = products
        .hosted()
        .enabled
        .iter()
        .map(|id| {
            json!({
                "id": id,
                "host_app": products.hosted().host_apps.get(id),
            })
        })
        .collect();
    Ok(Json(json!({ "data": { "apps": apps, "features": features } })))
}

pub(crate) async fn create_product(
    user: CurrentUser,
    State(products): State<SharedProductRegistry>,
    State(shell_resolver): State<crate::SharedShellResolver>,
    State(audit): State<SharedAudit>,
    Json(product): Json<Product>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.product.update")?;
    require_platform_console(&user)?;
    if products.snapshot().get(&product.id).is_some() {
        return Err(WebError::Conflict("product already exists".into()));
    }
    products
        .upsert(product.clone())
        .await
        .map_err(WebError::BadRequest)?;
    shell_resolver.clear();
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.product_catalog",
        Some(&product.id),
        "create",
        None,
        serde_json::to_value(&product).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": product })))
}

pub(crate) async fn update_product(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(apps): State<SharedAppCatalog>,
    State(products): State<SharedProductRegistry>,
    State(scope): State<SharedTenantScope>,
    State(users): State<SharedUsers>,
    State(inv): State<SharedInvalidation>,
    State(shell_resolver): State<crate::SharedShellResolver>,
    State(audit): State<SharedAudit>,
    Json(mut product): Json<Product>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.product.update")?;
    require_platform_console(&user)?;
    let before = products
        .snapshot()
        .get(&id)
        .cloned()
        .ok_or(WebError::NotFound)?;
    product.id = id;
    let apps_changed = before.apps.iter().collect::<BTreeSet<_>>()
        != product.apps.iter().collect::<BTreeSet<_>>();
    products
        .upsert(product.clone())
        .await
        .map_err(WebError::BadRequest)?;
    if apps_changed {
        let product_catalog = products.snapshot();
        let sync = crate::EntitlementSync {
            catalog: catalog.as_ref(),
            apps: apps.as_ref(),
            products: product_catalog.as_ref(),
            scope: scope.as_ref(),
            users: users.as_ref(),
            inv: inv.as_ref(),
            shell_resolver: shell_resolver.as_ref(),
        };
        sync.sync_product(&product.id)
            .await
            .map_err(WebError::Internal)?;
    } else {
        shell_resolver.clear();
    }
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.product_catalog",
        Some(&product.id),
        "update",
        serde_json::to_value(&before).ok(),
        serde_json::to_value(&product).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": product })))
}

pub(crate) async fn delete_product(
    user: CurrentUser,
    Path(id): Path<String>,
    State(products): State<SharedProductRegistry>,
    State(shell_resolver): State<crate::SharedShellResolver>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.product.update")?;
    require_platform_console(&user)?;
    let before = products
        .snapshot()
        .get(&id)
        .cloned()
        .ok_or(WebError::NotFound)?;
    products.delete(id.clone()).await.map_err(|error| {
        if error.contains("product_in_use") {
            WebError::Conflict("product is assigned to a tenant".into())
        } else {
            WebError::Internal(error)
        }
    })?;
    shell_resolver.clear();
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.product_catalog",
        Some(&id),
        "delete",
        serde_json::to_value(&before).ok(),
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}
