//! Runtime product catalog (ADR-030 §4.5).
//!
//! `products.toml` seeds an empty store at boot; afterwards the database is the
//! authority. Edits narrow app entitlements and optional shell packs.

use super::tenants::require_platform_console;
use super::*;
use crate::app_catalog::SharedAppCatalog;
use crate::catalog::RoleRecord;
use crate::product_catalog::{Product, SharedProductRegistry};
use forge_admin_runtime::{append_audit, SharedAudit};
use std::collections::{BTreeSet, HashMap};
use axum::extract::{Path, State};
use axum::Json;

/// Menu ids must exist and belong to the scope's application. Runtime filtering
/// tolerates removed menus; this save-time check keeps configured products
/// coherent (no cross-app menus, no typos).
async fn validate_menu_scope(
    apps: &crate::app_catalog::AppCatalog,
    catalog: &dyn crate::catalog::CatalogStore,
    product: &Product,
) -> Result<(), WebError> {
    use crate::product_catalog::ProductMenuMode;
    if product.menu_mode != ProductMenuMode::Explicit {
        return Ok(());
    }
    let menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    let by_id: HashMap<String, crate::catalog::MenuRecord> =
        menus.into_iter().map(|menu| (menu.id.clone(), menu)).collect();
    for scope in &product.menu_scope {
        for id in &scope.menu_ids {
            let menu = by_id
                .get(id)
                .ok_or_else(|| WebError::BadRequest("product_menu_unknown".into()))?;
            let resolved = crate::app_catalog::resolve_menu_app_key(
                &menu.id,
                menu.owner_id.as_deref(),
                menu.parent_id.as_deref(),
                &by_id,
                apps,
            );
            if resolved.as_deref() != Some(scope.app_key.as_str()) {
                return Err(WebError::BadRequest(
                    "product_menu_scope_cross_app".into(),
                ));
            }
        }
    }
    Ok(())
}

/// Re-derive the product's system roles (deployment + assigned tenants) and
/// clamp its business roles to the new menu ceiling.
///
/// Runs on **every** save, not only when the application set changed: menu and
/// hosted-feature edits move the ceiling too. The store owns both the write and
/// the holder resync, so the response never reflects an unsynced product.
async fn sync_system_roles(
    catalog: &dyn crate::catalog::CatalogStore,
    users: &dyn forge_auth::UserDirectory,
    inv: &dyn forge_kernel::core::SessionInvalidation,
    products: &crate::product_catalog::ProductRegistry,
    product: &Product,
) -> Result<(), WebError> {
    crate::role_product::sync_product_system_roles(
        catalog,
        users,
        inv,
        products.apps(),
        products.hosted(),
        product,
    )
    .await
    .map_err(WebError::Internal)?;
    Ok(())
}

/// Usage counters for the editor's cascade warning: how many tenants hold each
/// product and how many roles (system and business alike) carry its
/// `product_id`. Additive list-only fields — neither lives on [`Product`].
struct ProductUsage {
    tenant_counts: HashMap<String, u64>,
    role_counts: HashMap<String, u64>,
}

impl ProductUsage {
    /// Pure aggregation over the two deployment-wide row sets: distinct tenants
    /// per product and roles per product (system and business alike).
    fn from_rows(tenant_products: &[(String, String)], roles: &[RoleRecord]) -> Self {
        let mut tenants: HashMap<&str, BTreeSet<&str>> = HashMap::new();
        for (tenant_id, product_id) in tenant_products {
            tenants
                .entry(product_id.as_str())
                .or_default()
                .insert(tenant_id.as_str());
        }
        let mut role_counts: HashMap<String, u64> = HashMap::new();
        for role in roles {
            if let Some(product_id) = role.product_id.as_deref() {
                *role_counts.entry(product_id.to_owned()).or_default() += 1;
            }
        }
        Self {
            tenant_counts: tenants
                .into_iter()
                .map(|(product_id, tenant_ids)| (product_id.to_owned(), tenant_ids.len() as u64))
                .collect(),
            role_counts,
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
            map.insert(
                "role_count".into(),
                json!(self.role_counts.get(&product.id).copied().unwrap_or(0)),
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
    let by_id: HashMap<String, crate::catalog::MenuRecord> =
        menus.iter().map(|menu| (menu.id.clone(), menu.clone())).collect();
    let mut apps = Vec::new();
    for entry in products.apps().entries() {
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
        let app_menus: Vec<Value> = menus
            .iter()
            .filter(|menu| menu.menu_type != "button")
            .filter(|menu| {
                crate::app_catalog::resolve_menu_app_key(
                    &menu.id,
                    menu.owner_id.as_deref(),
                    menu.parent_id.as_deref(),
                    &by_id,
                    products.apps(),
                )
                .as_deref()
                    == Some(entry.app_key.as_str())
            })
            .map(|menu| {
                json!({
                    "id": menu.id,
                    "title": menu.title,
                    "title_i18n": menu.title_i18n,
                    "parent_id": menu.parent_id,
                    "menu_type": menu.menu_type,
                })
            })
            .collect();
        apps.push(json!({
            "app_key": entry.app_key,
            "title": entry.title,
            "packs": packs,
            "menus": app_menus,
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
    State(catalog): State<SharedCatalog>,
    State(apps): State<SharedAppCatalog>,
    State(products): State<SharedProductRegistry>,
    State(users): State<SharedUsers>,
    State(inv): State<SharedInvalidation>,
    State(shell_resolver): State<crate::SharedShellResolver>,
    State(audit): State<SharedAudit>,
    Json(product): Json<Product>,
) -> Result<Json<Value>, WebError> {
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
    sync_system_roles(
        catalog.as_ref(),
        users.as_ref(),
        inv.as_ref(),
        &products,
        &product,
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
    validate_menu_scope(apps.as_ref(), catalog.as_ref(), &product).await?;
    let apps_changed = before.apps.iter().collect::<BTreeSet<_>>()
        != product.apps.iter().collect::<BTreeSet<_>>();
    products
        .upsert(product.clone())
        .await
        .map_err(WebError::BadRequest)?;
    if apps_changed {
        let sync = crate::EntitlementSync {
            catalog: catalog.as_ref(),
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
    sync_system_roles(
        catalog.as_ref(),
        users.as_ref(),
        inv.as_ref(),
        &products,
        &product,
    )
    .await?;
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
    // The product is gone, so nothing re-derives its roles: drop them (holders
    // included) or they keep granting menus of a product that no longer exists.
    crate::role_product::delete_product_system_roles(
        catalog.as_ref(),
        users.as_ref(),
        inv.as_ref(),
        &id,
    )
    .await
    .map_err(WebError::Internal)?;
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
    use super::ProductUsage;
    use crate::catalog::RoleRecord;

    fn role(product_id: Option<&str>, system: bool) -> RoleRecord {
        RoleRecord {
            product_id: product_id.map(str::to_owned),
            system,
            ..RoleRecord::default()
        }
    }

    #[test]
    fn from_rows_dedups_tenants_and_counts_system_and_business_roles() {
        let rows = vec![
            ("tenant-a".to_owned(), "commerce.suite".to_owned()),
            // The same tenant granted twice still counts once.
            ("tenant-a".to_owned(), "commerce.suite".to_owned()),
            ("tenant-b".to_owned(), "commerce.suite".to_owned()),
            ("tenant-a".to_owned(), "crm.starter".to_owned()),
        ];
        let roles = vec![
            role(Some("commerce.suite"), true),
            role(Some("commerce.suite"), false),
            role(Some("commerce.suite"), false),
            // A role outside any product contributes to no counter.
            role(None, false),
            role(Some("crm.starter"), true),
        ];

        let usage = ProductUsage::from_rows(&rows, &roles);

        assert_eq!(usage.tenant_counts.get("commerce.suite"), Some(&2));
        assert_eq!(usage.tenant_counts.get("crm.starter"), Some(&1));
        assert_eq!(usage.tenant_counts.len(), 2);
        assert_eq!(usage.role_counts.get("commerce.suite"), Some(&3));
        assert_eq!(usage.role_counts.get("crm.starter"), Some(&1));
        assert_eq!(usage.role_counts.len(), 2);
    }
}

/// Save-time `menu_scope` validation: the ceiling expands to subtrees, so a
/// button of a product page is itself a legal scope entry (it resolves to its
/// page's application through the ancestor chain).
#[cfg(test)]
mod menu_scope_validation {
    use super::*;
    use crate::app_catalog::AppCatalog;
    use crate::catalog::{MemoryCatalog, MenuRecord, MenuStore};
    use crate::product_catalog::{Product, ProductMenuMode, ProductMenuScope};
    use forge_admin_runtime::{ApplicationSurface, ShellIncludes};
    use forge_kernel::module::{ModuleDescriptor, ModuleKind};

    fn apps() -> AppCatalog {
        let descriptors = vec![
            ModuleDescriptor::new("forge.module.system").module_kind(ModuleKind::Platform),
            ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App),
        ];
        let surface = |owner: &str| {
            (
                owner.to_string(),
                ApplicationSurface {
                    title: owner.into(),
                    title_i18n: Default::default(),
                    icon: None,
                    sort: 1,
                    home_path: "/x".into(),
                    includes: ShellIncludes::default(),
                },
            )
        };
        AppCatalog::build(
            &descriptors,
            &[
                surface("forge.module.system"),
                surface("forge.module.mall"),
            ],
        )
        .expect("apps")
    }

    fn menu(id: &str, menu_type: &str, parent: Option<&str>, owner: Option<&str>) -> MenuRecord {
        MenuRecord {
            id: id.into(),
            parent_id: parent.map(str::to_string),
            title: id.into(),
            menu_type: menu_type.into(),
            owner_id: owner.map(str::to_string),
            enabled: true,
            ..Default::default()
        }
    }

    async fn catalog() -> MemoryCatalog {
        let catalog = MemoryCatalog::new();
        catalog
            .save_menu(menu("system.users", "menu", None, Some("forge.module.system")))
            .await
            .unwrap();
        // Owner-less button: its application comes from the ancestor page.
        catalog
            .save_menu(menu(
                "button:system.user.create",
                "button",
                Some("system.users"),
                None,
            ))
            .await
            .unwrap();
        catalog
            .save_menu(menu("mall.orders", "menu", None, Some("forge.module.mall")))
            .await
            .unwrap();
        catalog
            .save_menu(menu(
                "button:mall.order.refund",
                "button",
                Some("mall.orders"),
                None,
            ))
            .await
            .unwrap();
        catalog
    }

    fn product(app_key: &str, menu_ids: &[&str]) -> Product {
        Product {
            id: "tenant.admin".into(),
            title: "Tenant admin".into(),
            apps: vec![app_key.into()],
            menu_mode: ProductMenuMode::Explicit,
            menu_scope: vec![ProductMenuScope {
                app_key: app_key.into(),
                menu_ids: menu_ids.iter().map(|id| (*id).to_string()).collect(),
            }],
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn explicit_scope_accepts_a_button_configured_directly() {
        let catalog = catalog().await;
        validate_menu_scope(
            &apps(),
            &catalog,
            &product("forge.app.platform", &["button:system.user.create"]),
        )
        .await
        .expect("a button of an app page is a legal explicit scope entry");
    }

    #[tokio::test]
    async fn explicit_scope_rejects_a_button_of_a_foreign_app() {
        let catalog = catalog().await;
        let err = validate_menu_scope(
            &apps(),
            &catalog,
            &product("forge.app.platform", &["button:mall.order.refund"]),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, WebError::BadRequest(ref code) if code == "product_menu_scope_cross_app"),
            "{err:?}"
        );
    }
}
