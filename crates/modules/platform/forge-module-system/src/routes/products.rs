//! Runtime product catalog (ADR-030 §4.5).
//!
//! `products.toml` seeds an empty store at boot; afterwards the database is the
//! authority. Edits narrow app entitlements and optional shell packs.
#![cfg_attr(not(feature = "platform-console"), allow(dead_code))]

use super::tenants::require_platform_console;
use super::*;
use crate::app_catalog::SharedAppCatalog;
use crate::catalog::RoleRecord;
use crate::product_catalog::{Product, SharedProductRegistry};
use crate::tenant::SharedTenantScope;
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

/// Single-tenant invariant: the reserved `default` tenant holds **every**
/// catalog product, so a product write moves the tenant assignment with it.
///
/// - `create` reconciles **before** the new product's system roles are derived,
///   so `default:sys:{product}` is built from the final assignment.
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
    State(scope): State<SharedTenantScope>,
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
    // Single mode: the reserved tenant now holds this product, so reconcile the
    // assignment before deriving any role from it.
    reconcile_single_tenant_products(
        catalog.as_ref(),
        scope.as_ref(),
        products.snapshot().as_ref(),
        None,
    )
    .await?;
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
    shell_resolver.clear();
    // The product is gone, so no role may reference it: drop every role of the
    // product in both domains (holders stripped before the row, sessions
    // refreshed) or they keep granting menus of a product that no longer exists
    // and become uneditable (the console cannot resolve the product).
    //
    // Accepted order: the product row is deleted **before** this cascade (the
    // product store owns its own transaction), so a failure here leaves roles
    // naming a product the catalog no longer has. That window is repaired at the
    // next boot by `role_product::delete_orphan_product_roles`, which applies the
    // same deletion (holder strip + row delete) to every role of a catalog-absent
    // product — so the repair is the cascade, deferred, not a second policy.
    crate::role_product::delete_product_roles(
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

/// Single-tenant invariant at the product surface: the reserved tenant holds the
/// whole catalog, so a product write reconciles the assignment around the write
/// (before the new product's roles on create, before the delete on delete).
#[cfg(test)]
mod single_tenant_routes {
    use super::*;
    use crate::catalog::{MemoryCatalog, TenantRecord, TenantStatus};
    use crate::product_catalog::ProductRegistry;
    use crate::tenant::TenantScope;
    use crate::AppCatalog;
    use forge_admin_runtime::{ApplicationSurface, MemoryAuditLog, ShellIncludes};
    use forge_auth::{CurrentUser, MemoryUserDirectory};
    use forge_kernel::core::{AttrMap, Identity, NoopSessionInvalidation, SINGLE_TENANT_ID};
    use forge_kernel::module::{ModuleDescriptor, ModuleKind};
    use std::sync::Arc;

    const CONSOLE: &str = "platform.console";
    const COMMERCE: &str = "commerce.suite";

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

    fn product(id: &str, app: &str) -> Product {
        Product {
            id: id.into(),
            title: id.into(),
            apps: vec![app.into()],
            ..Default::default()
        }
    }

    /// Platform console actor: product writes are a deployment-domain surface.
    fn platform_admin() -> CurrentUser {
        let attrs = AttrMap::new();
        CurrentUser {
            session_id: "s1".into(),
            user: forge_auth::UserAccount {
                id: "admin".into(),
                username: "admin".into(),
                password: String::new(),
                status: forge_auth::UserStatus::Active,
                permissions: vec!["*".into()],
                perm_version: 1,
                deleted: false,
                attrs: attrs.clone(),
                allowed_entries: vec![],
                locale: "zh-CN".into(),
                is_super_admin: true,
            },
            identity: Identity {
                user_id: Some("admin".into()),
                entry: None,
                attrs,
                perm_version: 1,
            },
            tenant: forge_auth::TenantBinding::Global,
            product_id: None,
        }
    }

    struct Fixture {
        catalog: SharedCatalog,
        apps: SharedAppCatalog,
        products: SharedProductRegistry,
        users: SharedUsers,
        inv: SharedInvalidation,
        shell: crate::SharedShellResolver,
        audit: SharedAudit,
        scope: SharedTenantScope,
    }

    async fn fixture(seed: Vec<Product>) -> Fixture {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let apps: SharedAppCatalog = Arc::new(apps());
        let products: SharedProductRegistry = Arc::new(
            ProductRegistry::load(
                catalog.clone(),
                apps.clone(),
                Arc::new(crate::AppShellIndex::default()),
                crate::product_catalog::HostedFeatures::default(),
                seed,
            )
            .await
            .expect("product registry"),
        );
        let scope: SharedTenantScope = Arc::new(TenantScope::Single);
        let shell: crate::SharedShellResolver = Arc::new(crate::ShellResolver::new(
            Arc::new(crate::AppShellIndex::default()),
            products.clone(),
            catalog.clone(),
            TenantScope::Single,
            std::time::Duration::from_secs(60),
        ));
        Fixture {
            catalog,
            apps,
            products,
            users: Arc::new(MemoryUserDirectory::new()),
            inv: Arc::new(NoopSessionInvalidation),
            shell,
            audit: MemoryAuditLog::shared(),
            scope,
        }
    }

    /// The boot shape: `default` holds `product_ids` and every product derived
    /// its system roles.
    async fn settled(fixture: &Fixture, product_ids: &[&str]) {
        fixture
            .catalog
            .update_tenant_with_products(
                TenantRecord {
                    id: SINGLE_TENANT_ID.into(),
                    name: "Default".into(),
                    status: TenantStatus::Active,
                    description: None,
                    created_at: 1,
                    updated_at: 1,
                },
                product_ids.iter().map(|id| (*id).to_string()).collect(),
            )
            .await
            .unwrap();
        let snapshot = fixture.products.snapshot();
        for id in product_ids {
            crate::role_product::sync_product_system_roles(
                fixture.catalog.as_ref(),
                fixture.users.as_ref(),
                fixture.inv.as_ref(),
                fixture.products.apps(),
                fixture.products.hosted(),
                snapshot.get(id).expect("product"),
            )
            .await
            .unwrap();
        }
    }

    async fn created(fixture: &Fixture, product: Product) -> Result<Json<Value>, WebError> {
        create_product(
            platform_admin(),
            State(fixture.catalog.clone()),
            State(fixture.apps.clone()),
            State(fixture.products.clone()),
            State(fixture.users.clone()),
            State(fixture.inv.clone()),
            State(fixture.scope.clone()),
            State(fixture.shell.clone()),
            State(fixture.audit.clone()),
            Json(product),
        )
        .await
    }

    async fn deleted(fixture: &Fixture, id: &str) -> Result<Json<Value>, WebError> {
        delete_product(
            platform_admin(),
            Path(id.to_string()),
            State(fixture.catalog.clone()),
            State(fixture.products.clone()),
            State(fixture.users.clone()),
            State(fixture.inv.clone()),
            State(fixture.scope.clone()),
            State(fixture.shell.clone()),
            State(fixture.audit.clone()),
        )
        .await
    }

    #[tokio::test]
    async fn single_mode_create_assigns_the_product_before_deriving_its_roles() {
        let fixture = fixture(vec![product(CONSOLE, "forge.app.platform")]).await;
        settled(&fixture, &[CONSOLE]).await;

        let _ = created(&fixture, product(COMMERCE, "forge.app.mall"))
            .await
            .expect("create");

        assert_eq!(
            fixture
                .catalog
                .list_tenant_products(SINGLE_TENANT_ID.into())
                .await
                .unwrap(),
            vec![COMMERCE.to_string(), CONSOLE.to_string()],
            "the reserved tenant follows the catalog on create"
        );
        // The tenant role of the new product exists, so the assignment was
        // reconciled *before* the derivation.
        assert!(fixture
            .catalog
            .get_role(
                SINGLE_TENANT_ID.into(),
                crate::role_product::tenant_system_role_id(SINGLE_TENANT_ID, COMMERCE),
            )
            .await
            .unwrap()
            .is_some());
        assert!(fixture
            .catalog
            .get_platform_role(crate::role_product::deployment_system_role_id(COMMERCE))
            .await
            .unwrap()
            .is_some());
    }

    #[tokio::test]
    async fn single_mode_delete_unassigns_before_deleting_the_product() {
        let fixture = fixture(vec![
            product(CONSOLE, "forge.app.platform"),
            product(COMMERCE, "forge.app.mall"),
        ])
        .await;
        settled(&fixture, &[CONSOLE, COMMERCE]).await;

        let _ = deleted(&fixture, COMMERCE).await.expect("delete");

        assert_eq!(
            fixture
                .catalog
                .list_tenant_products(SINGLE_TENANT_ID.into())
                .await
                .unwrap(),
            vec![CONSOLE.to_string()],
            "the reserved tenant drops the deleted product"
        );
        assert!(fixture.products.snapshot().get(COMMERCE).is_none());
        assert!(fixture
            .catalog
            .get_role(
                SINGLE_TENANT_ID.into(),
                crate::role_product::tenant_system_role_id(SINGLE_TENANT_ID, COMMERCE),
            )
            .await
            .unwrap()
            .is_none());
        assert!(fixture
            .catalog
            .get_platform_role(crate::role_product::deployment_system_role_id(COMMERCE))
            .await
            .unwrap()
            .is_none());
    }

    /// Multi mode keeps operator assignments: the delete is still refused while
    /// a tenant holds the product.
    #[tokio::test]
    async fn multi_mode_delete_keeps_the_product_in_use_guard() {
        let fixture = fixture(vec![product(COMMERCE, "forge.app.mall")]).await;
        fixture
            .catalog
            .update_tenant_with_products(
                TenantRecord {
                    id: "t1".into(),
                    name: "t1".into(),
                    status: TenantStatus::Active,
                    description: None,
                    created_at: 1,
                    updated_at: 1,
                },
                vec![COMMERCE.to_string()],
            )
            .await
            .unwrap();
        let multi = Fixture {
            scope: Arc::new(TenantScope::Multi),
            ..fixture
        };

        let err = deleted(&multi, COMMERCE).await.unwrap_err();

        assert!(
            matches!(err, WebError::Conflict(ref message) if message.contains("assigned to a tenant")),
            "{err:?}"
        );
        assert!(multi.products.snapshot().get(COMMERCE).is_some());
    }

    /// The catalog a product delete leaves behind is the align input: an empty
    /// remaining catalog still clears the assignment (no leftover grant).
    #[tokio::test]
    async fn single_mode_delete_of_the_last_product_empties_the_assignment() {
        let fixture = fixture(vec![product(CONSOLE, "forge.app.platform")]).await;
        settled(&fixture, &[CONSOLE]).await;

        let _ = deleted(&fixture, CONSOLE).await.expect("delete");

        assert!(fixture
            .catalog
            .list_tenant_products(SINGLE_TENANT_ID.into())
            .await
            .unwrap()
            .is_empty());
        assert!(fixture.catalog.list_all_roles().await.unwrap().is_empty());
    }
}
