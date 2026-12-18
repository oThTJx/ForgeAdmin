//! Runtime product catalog (ADR-030 §4.5).
//!
//! `products.toml` seeds an empty store at boot; afterwards the database is the
//! authority. Edits narrow app entitlements and optional shell packs.
#![cfg_attr(not(feature = "platform-console"), allow(dead_code))]

use super::tenants::require_platform_console;
use super::*;
use crate::app_catalog::{resolve_menu_owner_id, SharedAppCatalog};
use crate::catalog::{MenuRecord, RoleRecord};
use crate::product_catalog::{Product, SharedProductRegistry};
use crate::tenant::SharedTenantScope;
use axum::extract::{Path, State};
use axum::Json;
use forge_admin_runtime::{append_audit, SharedAudit};
use std::collections::{BTreeSet, HashMap};

/// Every capability menu id in a product must exist, be a capability menu, and
/// belong to either one of the product's selected applications or one of its
/// selected Hosted features.
async fn validate_menu_scope(
    apps: &crate::app_catalog::AppCatalog,
    catalog: &dyn crate::catalog::CatalogStore,
    product: &Product,
) -> Result<(), WebError> {
    let menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    let by_id: HashMap<String, MenuRecord> = menus
        .iter()
        .map(|menu| (menu.id.clone(), menu.clone()))
        .collect();
    for id in &product.capability_menu_ids {
        let Some(menu) = by_id.get(id) else {
            return Err(WebError::BadRequest(
                "product_capability_menu_unknown".into(),
            ));
        };
        if menu.surface != crate::MenuSurface::Capability {
            return Err(WebError::BadRequest(
                "product_capability_menu_not_capability".into(),
            ));
        }
        let owner = resolve_menu_owner_id(
            menu.id.as_str(),
            menu.owner_id.as_deref(),
            menu.parent_id.as_deref(),
            &by_id,
        );
        let allowed = owner.as_deref().is_some_and(|owner| {
            product.features.iter().any(|feature| feature == owner)
                || apps
                    .app_key_for_menu_owner(owner)
                    .is_some_and(|app| product.apps.iter().any(|selected| selected == app))
        });
        if !allowed {
            return Err(WebError::BadRequest(
                "product_capability_menu_out_of_scope".into(),
            ));
        }
    }
    Ok(())
}

fn menu_json(menu: &MenuRecord, app_key: Option<&str>) -> Value {
    json!({
        "id": menu.id,
        "title": menu.title,
        "title_i18n": menu.title_i18n,
        "parent_id": menu.parent_id,
        "menu_type": menu.menu_type,
        "app_key": app_key,
        "owner_id": menu.owner_id,
    })
}

fn build_product_options(
    products: &crate::product_catalog::ProductRegistry,
    menus: &[MenuRecord],
) -> Value {
    let by_id: HashMap<String, MenuRecord> = menus
        .iter()
        .map(|menu| (menu.id.clone(), menu.clone()))
        .collect();
    let hosted = products.hosted();
    let capability_menus: Vec<Value> = menus
        .iter()
        .filter(|menu| menu.surface == crate::MenuSurface::Capability && menu.menu_type != "button")
        .map(|menu| menu_json(menu, None))
        .collect();
    let base_menus: Vec<Value> = menus
        .iter()
        .filter(|menu| menu.surface == crate::MenuSurface::Base && menu.menu_type != "button")
        .map(|menu| menu_json(menu, None))
        .collect();
    let apps: Vec<Value> = products
        .apps()
        .entries()
        .iter()
        .map(|entry| {
            let app_menus: Vec<Value> = menus
                .iter()
                .filter(|menu| {
                    menu.surface == crate::MenuSurface::Capability && menu.menu_type != "button"
                })
                .filter(|menu| {
                    resolve_menu_owner_id(
                        menu.id.as_str(),
                        menu.owner_id.as_deref(),
                        menu.parent_id.as_deref(),
                        &by_id,
                    )
                    .and_then(|owner| {
                        products
                            .apps()
                            .app_key_for_menu_owner(&owner)
                            .map(str::to_string)
                    })
                    .as_deref()
                        == Some(entry.app_key.as_str())
                })
                .map(|menu| menu_json(menu, Some(entry.app_key.as_str())))
                .collect();
            json!({
                "app_key": entry.app_key,
                "title": entry.title,
                "menus": app_menus,
            })
        })
        .collect();
    let hosted_features: Vec<Value> = hosted
        .enabled
        .iter()
        .map(|id| {
            let feature_menus: Vec<&MenuRecord> = menus
                .iter()
                .filter(|menu| {
                    menu.surface == crate::MenuSurface::Capability
                        && menu.menu_type != "button"
                        && resolve_menu_owner_id(
                            menu.id.as_str(),
                            menu.owner_id.as_deref(),
                            menu.parent_id.as_deref(),
                            &by_id,
                        )
                        .as_deref()
                            == Some(id.as_str())
                })
                .collect();
            let title = feature_menus
                .first()
                .map(|menu| menu.title.clone())
                .unwrap_or_else(|| id.clone());
            let host_apps = hosted.host_apps.get(id).cloned().unwrap_or_default();
            json!({
                "id": id,
                "title": title,
                "host_apps": host_apps,
                "menus": feature_menus.iter().map(|menu| menu_json(menu, None)).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({
        "apps": apps,
        "base_menus": base_menus,
        "capability_menus": capability_menus,
        "hosted_features": hosted_features,
    })
}

/// Single-tenant invariant: the reserved `default` tenant holds **every**
/// catalog product, so a product write moves the tenant assignment with it.
///
/// - `create` reconciles the reserved tenant assignment with the catalog.
/// - `delete` unassigns first: `product_in_use` refuses a delete while a tenant
///   still holds the product, and the tenant assignment is a derivation here,
///   not operator data to preserve.
///
/// Multi mode has no such invariant (assignments are operator input) and is a
/// no-op; so is a single-mode write whose catalog already matches (the align
/// writes nothing). Passing the post-upsert snapshot on create and the
/// pre-delete snapshot with `skip` on delete makes both calls one code path.
async fn reconcile_single_tenant_products(
    catalog: &dyn crate::catalog::CatalogStore,
    scope: &crate::tenant::TenantScope,
    current: &crate::product_catalog::ProductCatalog,
    skip: Option<&str>,
) -> Result<(), WebError> {
    if *scope != crate::tenant::TenantScope::Single {
        return Ok(());
    }
    let product_ids = crate::tenant_provision::single_tenant_product_ids(current)
        .into_iter()
        .filter(|product_id| skip != Some(product_id.as_str()))
        .collect();
    crate::tenant_provision::align_single_tenant_products(catalog, product_ids)
        .await
        .map_err(WebError::Internal)?;
    Ok(())
}

/// Usage counters for the editor's cascade warning: how many tenants hold each
/// product and how many roles (system and business alike) carry its
/// `product_id`. Additive list-only fields — neither lives on [`Product`].
struct ProductUsage {
    tenant_counts: HashMap<String, u64>,
}

impl ProductUsage {
    /// Pure aggregation over the two deployment-wide row sets: distinct tenants
    /// per product and roles per product (system and business alike).
    fn from_rows(tenant_products: &[(String, String)], _roles: &[RoleRecord]) -> Self {
        let mut tenants: HashMap<&str, BTreeSet<&str>> = HashMap::new();
        for (tenant_id, product_id) in tenant_products {
            tenants
                .entry(product_id.as_str())
                .or_default()
                .insert(tenant_id.as_str());
        }
        Self {
            tenant_counts: tenants
                .into_iter()
                .map(|(product_id, tenant_ids)| (product_id.to_owned(), tenant_ids.len() as u64))
                .collect(),
        }
    }

    async fn load(catalog: &dyn crate::catalog::CatalogStore) -> Result<Self, WebError> {
        let tenant_products = catalog
            .list_all_tenant_products()
            .await
            .map_err(WebError::Internal)?;
        let roles = catalog.list_all_roles().await.map_err(WebError::Internal)?;
        Ok(Self::from_rows(&tenant_products, &roles))
    }

    fn decorate(&self, product: &Product) -> Value {
        let mut value = json!(product);
        if let Value::Object(map) = &mut value {
            map.insert(
                "tenant_count".into(),
                json!(self.tenant_counts.get(&product.id).copied().unwrap_or(0)),
            );
        }
        value
    }
}

pub(crate) async fn list_products(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(products): State<SharedProductRegistry>,
) -> Result<Json<Value>, WebError> {
    require_any_perm(&user, &["system.product.access", "system.tenant.access"])?;
    require_platform_console(&user)?;
    let usage = ProductUsage::load(catalog.as_ref()).await?;
    let snapshot = products.snapshot();
    let data: Vec<Value> = snapshot
        .entries()
        .iter()
        .map(|product| usage.decorate(product))
        .collect();
    Ok(Json(json!({ "data": data })))
}

pub(crate) async fn product_options(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(products): State<SharedProductRegistry>,
) -> Result<Json<Value>, WebError> {
    require_any_perm(&user, &["system.product.access", "system.tenant.access"])?;
    require_platform_console(&user)?;
    let menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    Ok(Json(json!({
        "data": build_product_options(products.as_ref(), &menus)
    })))
}

pub(crate) async fn create_product(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(apps): State<SharedAppCatalog>,
    State(products): State<SharedProductRegistry>,
    State(scope): State<SharedTenantScope>,
    State(shell_resolver): State<crate::SharedShellResolver>,
    State(audit): State<SharedAudit>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, WebError> {
    let product: Product =
        serde_json::from_value(body).map_err(|error| WebError::BadRequest(error.to_string()))?;
    require_perm(&user, "system.product.update")?;
    require_platform_console(&user)?;
    if products.snapshot().get(&product.id).is_some() {
        return Err(WebError::Conflict("product already exists".into()));
    }
    validate_menu_scope(apps.as_ref(), catalog.as_ref(), &product).await?;
    products
        .upsert(product.clone())
        .await
        .map_err(WebError::BadRequest)?;
    shell_resolver.clear();
    // Single mode: the reserved tenant now holds this product, so reconcile the
    // assignment before deriving any role from it.
    reconcile_single_tenant_products(
        catalog.as_ref(),
        scope.as_ref(),
        products.snapshot().as_ref(),
        None,
    )
    .await?;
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
    State(users): State<SharedUsers>,
    State(inv): State<SharedInvalidation>,
    State(scope): State<SharedTenantScope>,
    State(shell_resolver): State<crate::SharedShellResolver>,
    State(audit): State<SharedAudit>,
    Json(body): Json<Value>,
) -> Result<Json<Value>, WebError> {
    let mut product: Product =
        serde_json::from_value(body).map_err(|error| WebError::BadRequest(error.to_string()))?;
    require_perm(&user, "system.product.update")?;
    require_platform_console(&user)?;
    let before = products
        .snapshot()
        .get(&id)
        .cloned()
        .ok_or(WebError::NotFound)?;
    product.id = id.clone();
    validate_menu_scope(apps.as_ref(), catalog.as_ref(), &product).await?;
    let changed = before.apps != product.apps
        || before.features != product.features
        || before.capability_menu_ids != product.capability_menu_ids
        || before.includes != product.includes;
    let affected_tenants: BTreeSet<String> = catalog
        .list_all_tenant_products()
        .await
        .map_err(WebError::Internal)?
        .into_iter()
        .filter(|(_, product_id)| product_id == &id)
        .map(|(tenant_id, _)| tenant_id)
        .collect();
    products
        .upsert(product.clone())
        .await
        .map_err(WebError::BadRequest)?;
    if changed {
        let snapshot = products.snapshot();
        let menus = catalog.list_menus().await.map_err(WebError::Internal)?;
        crate::authz_sync::strip_all_tenant_grants_to_ceiling(
            catalog.as_ref(),
            users.as_ref(),
            inv.as_ref(),
            snapshot.as_ref(),
            &menus,
        )
        .await
        .map_err(WebError::Internal)?;
        let single_default: Option<String> =
            (scope.as_ref() == &crate::tenant::TenantScope::Single).then(|| "default".to_string());
        for tenant_id in affected_tenants.iter().cloned().chain(single_default) {
            crate::authz_sync::revoke_tenant_member_sessions(
                catalog.as_ref(),
                inv.as_ref(),
                tenant_id.as_str(),
            )
            .await
            .map_err(WebError::Internal)?;
        }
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
    State(catalog): State<SharedCatalog>,
    State(products): State<SharedProductRegistry>,
    State(users): State<SharedUsers>,
    State(inv): State<SharedInvalidation>,
    State(scope): State<SharedTenantScope>,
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
    // Single mode: the reserved tenant's assignment is a derivation of the
    // catalog, so it is reconciled to the catalog-minus-this-product first —
    // otherwise `product_in_use` refuses the delete for a tenant that never
    // chose the assignment.
    reconcile_single_tenant_products(
        catalog.as_ref(),
        scope.as_ref(),
        products.snapshot().as_ref(),
        Some(id.as_str()),
    )
    .await?;
    products.delete(id.clone()).await.map_err(|error| {
        if error.contains("product_in_use") {
            WebError::Conflict("product is assigned to a tenant".into())
        } else {
            WebError::Internal(error)
        }
    })?;
    let snapshot = products.snapshot();
    let menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    let tenants = crate::authz_sync::strip_all_tenant_grants_to_ceiling(
        catalog.as_ref(),
        users.as_ref(),
        inv.as_ref(),
        snapshot.as_ref(),
        &menus,
    )
    .await
    .map_err(WebError::Internal)?;
    for tenant_id in tenants {
        crate::authz_sync::revoke_tenant_member_sessions(
            catalog.as_ref(),
            inv.as_ref(),
            tenant_id.as_str(),
        )
        .await
        .map_err(WebError::Internal)?;
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_catalog::{AppCatalog, PLATFORM_APP_KEY};
    use crate::catalog::{MemoryCatalog, MenuRecord, MenuStore};
    use crate::product_catalog::{HostedFeatures, Product, ProductRegistry};
    use forge_admin_runtime::{ApplicationSurface, ShellIncludes};
    use forge_kernel::module::{ModuleDescriptor, ModuleKind};
    use std::collections::BTreeMap;
    use std::sync::Arc;

    fn descriptors() -> Vec<ModuleDescriptor> {
        vec![
            ModuleDescriptor::new("forge.module.system").module_kind(ModuleKind::Platform),
            ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App),
            ModuleDescriptor::new("forge.module.distribution")
                .module_kind(ModuleKind::Hosted)
                .hosted_by(["forge.module.system", "forge.module.mall"]),
        ]
    }

    fn surface(title: &str, home: &str) -> (String, ApplicationSurface) {
        (
            title.into(),
            ApplicationSurface {
                title: title.into(),
                title_i18n: BTreeMap::new(),
                icon: None,
                sort: 1,
                home_path: home.into(),
                includes: ShellIncludes::default(),
            },
        )
    }

    fn apps() -> AppCatalog {
        AppCatalog::build(
            &descriptors(),
            &[
                surface("forge.module.system", "/"),
                surface("forge.module.mall", "/biz/mall"),
            ],
        )
        .expect("apps")
    }

    async fn menus() -> MemoryCatalog {
        let catalog = MemoryCatalog::new();
        catalog
            .save_menu(MenuRecord {
                id: "system.users".into(),
                title: "Users".into(),
                menu_type: "menu".into(),
                surface: crate::MenuSurface::Base,
                permission: Some("system.user.access".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        catalog
            .save_menu(MenuRecord {
                id: "biz.mall".into(),
                title: "Mall".into(),
                menu_type: "menu".into(),
                surface: crate::MenuSurface::Capability,
                owner_id: Some("forge.module.mall".into()),
                permission: Some("mall.access".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        catalog
            .save_menu(MenuRecord {
                id: "biz.distribution".into(),
                title: "Distribution".into(),
                menu_type: "menu".into(),
                surface: crate::MenuSurface::Capability,
                owner_id: Some("forge.module.distribution".into()),
                permission: Some("distribution.access".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        catalog
            .save_menu(MenuRecord {
                id: "system.tenants".into(),
                title: "Tenants".into(),
                menu_type: "menu".into(),
                surface: crate::MenuSurface::Control,
                permission: Some("system.tenant.access".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        catalog
    }

    fn product() -> Product {
        Product {
            id: "commerce".into(),
            title: "Commerce".into(),
            apps: vec!["forge.app.mall".into()],
            features: vec!["forge.module.distribution".into()],
            capability_menu_ids: vec!["biz.mall".into(), "biz.distribution".into()],
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn capability_menus_must_belong_to_selected_apps_or_features() {
        let catalog = menus().await;
        let apps = apps();
        validate_menu_scope(&apps, &catalog, &product())
            .await
            .expect("selected scope valid");

        let mut missing_feature = product();
        missing_feature.features.clear();
        let err = validate_menu_scope(&apps, &catalog, &missing_feature)
            .await
            .unwrap_err();
        assert!(format!("{err:?}").contains("out_of_scope"), "{err:?}");

        let mut control = product();
        control.capability_menu_ids = vec!["system.tenants".into()];
        let err = validate_menu_scope(&apps, &catalog, &control)
            .await
            .unwrap_err();
        assert!(format!("{err:?}").contains("not_capability"), "{err:?}");
    }

    #[tokio::test]
    async fn product_options_expose_hosted_features_and_scope_groups() {
        let catalog = menus().await;
        let apps = apps();
        let hosted = HostedFeatures::build(&descriptors(), &apps).unwrap();
        let registry = ProductRegistry::load(
            Arc::new(catalog),
            Arc::new(apps),
            Arc::new(crate::AppShellIndex::default()),
            hosted,
            vec![product()],
        )
        .await
        .unwrap();
        let menus = registry
            .apps()
            .entries()
            .iter()
            .map(|_| ())
            .collect::<Vec<_>>();
        assert_eq!(menus.len(), 2);
        // Reuse the same catalog data the handler reads for options.
        let stored = memory_menus().await;
        let options = build_product_options(&registry, &stored);
        let hosted = options["hosted_features"].as_array().unwrap();
        let distribution = hosted
            .iter()
            .find(|item| item["id"] == "forge.module.distribution")
            .expect("hosted feature");
        assert_eq!(
            distribution["host_apps"],
            json!(["forge.app.mall", "forge.app.platform"])
        );
        assert_eq!(distribution["menus"][0]["id"], "biz.distribution");
        let apps_json = options["apps"].as_array().unwrap();
        let mall = apps_json
            .iter()
            .find(|item| item["app_key"] == "forge.app.mall")
            .expect("mall app");
        assert_eq!(mall["menus"][0]["id"], "biz.mall");
        assert_eq!(options["base_menus"][0]["id"], "system.users");
        assert!(options["capability_menus"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == "biz.distribution"));
        let _ = PLATFORM_APP_KEY;
    }

    async fn memory_menus() -> Vec<MenuRecord> {
        let catalog = menus().await;
        catalog.list_menus().await.unwrap()
    }

    #[test]
    fn legacy_product_fields_are_rejected() {
        let parsed: Result<Product, _> = serde_json::from_value(json!({
            "id": "commerce",
            "title": "Commerce",
            "apps": ["forge.app.mall"],
            "menu_mode": "all"
        }));
        assert!(parsed.is_err(), "legacy menu_mode must be rejected");
        let parsed: Result<Product, _> = serde_json::from_value(json!({
            "id": "commerce",
            "title": "Commerce",
            "apps": ["forge.app.mall"],
            "capability_packs": []
        }));
        assert!(parsed.is_err(), "legacy capability_packs must be rejected");
    }
}
