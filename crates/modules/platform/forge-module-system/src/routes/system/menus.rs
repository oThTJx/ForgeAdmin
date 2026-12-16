use super::*;

use crate::app_catalog::{filter_menus_by_app, filter_menus_by_apps, resolve_menu_app_key};
use crate::product_catalog::ProductMenuMode;
use crate::tenant::TenantAccess;
use std::collections::HashMap;

pub(crate) async fn list_permission_codes(
    user: CurrentUser,
    State(codes): State<SharedPermissionCodes>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.access")?;
    Ok(Json(json!({ "data": codes.as_slice() })))
}

pub(crate) async fn list_menus_admin(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    require_any_perm(&user, &["system.menu.access", "system.role.access"])?;
    let mut menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    menus.sort_by(|a, b| a.sort.cmp(&b.sort).then_with(|| a.id.cmp(&b.id)));
    let total = menus.len();
    Ok(Json(json!({ "data": menus, "total": total })))
}

/// Menu forest visible to the actor.
///
/// Menu **definitions** stay global; visibility is
/// `definitions ∩ product applications ∩ bound membership's role menu_ids`
/// (ADR-030 §4, ADR-031 §4.2). The product branch reads no application grant:
/// the product's own menu ceiling and the actor's roles decide. Without a product
/// the legacy bound-application branch applies; an unbound session fails closed,
/// and a super administrator may request another **granted** application.
pub(crate) async fn menus_tree(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(scope): State<SharedTenantScope>,
    State(app_catalog): State<crate::app_catalog::SharedAppCatalog>,
    State(app_policy): State<crate::app_catalog::SharedAppAccessPolicy>,
    State(shell_resolver): State<crate::SharedShellResolver>,
    State(products): State<crate::SharedProductRegistry>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    let access = actor_access(&user, &scope)?;
    // Global (unscoped platform operator) sees every definition; a tenant context
    // resolves against that tenant's membership only.
    let (granted, wildcard) = match access_filter(access.as_ref()) {
        Some(tenant) => {
            let membership = catalog
                .get_membership(user.user.id.clone(), tenant.to_string())
                .await
                .map_err(WebError::Internal)?;
            let role_ids: BTreeSet<String> = membership
                .filter(|row| row.status == crate::catalog::MembershipStatus::Active)
                .map(|row| row.role_ids.into_iter().collect())
                .unwrap_or_default();
            let roles = catalog
                .list_roles(tenant.to_string())
                .await
                .map_err(WebError::Internal)?;
            let held = |role: &&RoleRecord| {
                role.status == RoleStatus::Active && role_ids.contains(&role.id)
            };
            let granted: BTreeSet<String> = roles
                .iter()
                .filter(held)
                .flat_map(|role| role.menu_ids.iter().cloned())
                .collect();
            // A builtin role means "every node" — but only inside its tenant and
            // only for the accounts holding it.
            let wildcard = crate::tenant::is_super_admin_actor(&user)
                || roles.iter().filter(held).any(|role| role.builtin);
            (granted, wildcard)
        }
        None => (BTreeSet::new(), crate::tenant::is_super_admin_actor(&user)),
    };
    let tenant = match &user.tenant {
        forge_auth::TenantBinding::Tenant { tenant_id } => Some(tenant_id.as_str()),
        forge_auth::TenantBinding::Global => None,
    };
    products
        .ensure_fresh(std::time::Duration::from_secs(5))
        .await
        .map_err(WebError::Internal)?;
    let product_catalog = products.snapshot();
    let product = user
        .product_id
        .as_deref()
        .and_then(|id| product_catalog.get(id));
    let listed = catalog.list_menus().await.map_err(WebError::Internal)?;
    let by_id: HashMap<String, crate::catalog::MenuRecord> = listed
        .iter()
        .map(|menu| (menu.id.clone(), menu.clone()))
        .collect();
    let mut legacy_app_key: Option<String> = None;
    let all = if let Some(product) = product {
        // The product definition is the whole navigation scope: every
        // application it ships, shaped by its explicit ceiling and the tenant's
        // Hosted features. No per-user application grant narrows it — what an
        // actor sees inside the scope stays a role (`menu_ids` / permission)
        // decision, applied by `authorized_menu_tree` below.
        let app_keys: BTreeSet<String> = product.apps.iter().cloned().collect();
        let mut primary = filter_menus_by_apps(listed.clone(), &app_keys, app_catalog.as_ref());
        if product.menu_mode == ProductMenuMode::Explicit {
            // Leaves are configured in the product; navigation also needs their
            // ancestor directories or the tree builder drops them.
            let allowed = product.expanded_menu_ids(&by_id);
            primary.retain(|menu| allowed.contains(&menu.id));
        }
        let mut features_union: BTreeSet<String> = BTreeSet::new();
        let mut views = Vec::new();
        for app_key in &app_keys {
            let resolved = shell_resolver
                .resolve(tenant, app_key)
                .await
                .map_err(WebError::Internal)?;
            features_union.extend(resolved.features.iter().cloned());
            views.push(resolved.view);
        }
        let primary: Vec<crate::catalog::MenuRecord> = primary
            .into_iter()
            .filter(|menu| {
                menu.owner_id
                    .as_deref()
                    .map(|owner| {
                        !shell_resolver.is_hosted_owner(owner) || features_union.contains(owner)
                    })
                    .unwrap_or(true)
            })
            .collect();
        let mut merged: BTreeMap<String, crate::catalog::MenuRecord> = BTreeMap::new();
        for view in &views {
            for menu in
                crate::menu_projection::project_shell_menus(primary.clone(), view.as_ref(), &listed)
            {
                merged.insert(menu.id.clone(), menu);
            }
        }
        merged.into_values().collect()
    } else {
        // TODO(T21): the no-product fallback still scopes menus by the bound
        // application and `?app=`. It is a transition shim; once every session
        // carries a product the product branch above is the only path.
        let app_key = resolve_menu_app(
            &user,
            &app_catalog,
            app_policy.as_ref(),
            access.as_ref(),
            params.get("app").map(String::as_str),
        )
        .await?;
        let primary = filter_menus_by_app(listed.clone(), &app_key, app_catalog.as_ref());
        let resolved = shell_resolver
            .resolve(tenant, &app_key)
            .await
            .map_err(WebError::Internal)?;
        let primary: Vec<_> = primary
            .into_iter()
            .filter(|menu| {
                menu.owner_id
                    .as_deref()
                    .map(|owner| {
                        !shell_resolver.is_hosted_owner(owner) || resolved.features.contains(owner)
                    })
                    .unwrap_or(true)
            })
            .collect();
        legacy_app_key = Some(app_key);
        crate::menu_projection::project_shell_menus(primary, resolved.view.as_ref(), &listed)
    };
    let mut tree = authorized_menu_tree(&user.user.permissions, &granted, wildcard, all);
    annotate_app_keys(&mut tree, &by_id, app_catalog.as_ref());
    crate::menu_projection::drop_empty_synthetic_dirs(&mut tree);
    Ok(Json(json!({
        "data": tree,
        "app_key": legacy_app_key,
        "product_id": user.product_id,
    })))
}

fn annotate_app_keys(
    nodes: &mut [crate::menu_tree::MenuTreeNode],
    by_id: &HashMap<String, crate::catalog::MenuRecord>,
    catalog: &crate::app_catalog::AppCatalog,
) {
    for node in nodes {
        node.app_key = resolve_menu_app_key(
            &node.menu.id,
            node.menu.owner_id.as_deref(),
            node.menu.parent_id.as_deref(),
            by_id,
            catalog,
        );
        annotate_app_keys(&mut node.children, by_id, catalog);
    }
}

/// Application whose subtree the menu query returns.
///
/// Unbound sessions fail closed (`app_selection_required`). An explicit
/// `?app=<key>` is honoured only when granted for the effective tenant and the
/// deployment allows multiple applications (a super administrator may target
/// another granted application, but never silently crosses scope).
async fn resolve_menu_app(
    user: &CurrentUser,
    app_catalog: &crate::app_catalog::AppCatalog,
    app_policy: &dyn crate::app_catalog::AppAccessPolicy,
    access: Option<&TenantAccess>,
    requested: Option<&str>,
) -> Result<String, WebError> {
    let bound = match (
        user.app_key.as_deref(),
        requested.map(str::trim).filter(|s| !s.is_empty()),
    ) {
        (None, _) if crate::tenant::is_super_admin_actor(user) => {
            // Ops console: unbound platform admins still resolve to the platform
            // application (e.g. brief window after a tenant switch race).
            crate::app_catalog::PLATFORM_APP_KEY.to_string()
        }
        (None, _) => {
            return Err(WebError::Forbidden(
                crate::routes::apps::APP_SELECTION_REQUIRED.into(),
            ))
        }
        (Some(bound), None) => bound.to_string(),
        (Some(bound), Some(requested)) if requested == bound => bound.to_string(),
        (Some(_), Some(requested)) => {
            if !app_catalog.contains(requested) {
                return Err(WebError::BadRequest("invalid_app".into()));
            }
            let tenant = access_filter(access).map(str::to_string);
            let multi_app = app_policy
                .multi_app_enabled(tenant.as_deref())
                .await
                .map_err(WebError::Internal)?;
            if !multi_app {
                return Err(WebError::Forbidden(
                    crate::routes::apps::APP_SCOPE_DENIED.into(),
                ));
            }
            if !crate::tenant::is_super_admin_actor(user) {
                return Err(WebError::Forbidden(
                    crate::routes::apps::APP_SCOPE_DENIED.into(),
                ));
            }
            requested.to_string()
        }
    };
    Ok(bound)
}

pub(crate) async fn permission_tree(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.access")?;
    let mut menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    menus.sort_by(|a, b| a.sort.cmp(&b.sort).then_with(|| a.id.cmp(&b.id)));
    Ok(Json(json!({ "data": build_menu_tree(&menus) })))
}

pub(crate) async fn save_menu(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(app_catalog): State<crate::app_catalog::SharedAppCatalog>,
    State(published): State<SharedPermissionCodes>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Json(write): Json<MenuWrite>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.menu.update")?;
    // Menus are shared configuration: visible to every tenant, so in required
    // mode only a platform administrator may change them.
    require_platform_admin(&user, &scope)?;
    let all = catalog.list_menus().await.map_err(WebError::Internal)?;
    let id = Uuid::new_v4().to_string();
    let menu = write.into_record(id, None, true);
    validate_menu(&menu, &all).map_err(|e| WebError::BadRequest(e.code().into()))?;
    validate_menu_app_domain(&menu, &all, app_catalog.as_ref())
        .map_err(|e| WebError::BadRequest(e.code().into()))?;
    validate_menu_permission(&menu, published.as_slice())?;
    catalog
        .save_menu(menu.clone())
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.menus",
        Some(&menu.id),
        "create",
        None,
        serde_json::to_value(&menu).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": menu })))
}

pub(crate) async fn save_menu_put(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(app_catalog): State<crate::app_catalog::SharedAppCatalog>,
    State(users): State<SharedUsers>,
    State(inv): State<SharedInvalidation>,
    State(published): State<SharedPermissionCodes>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Json(write): Json<MenuWrite>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.menu.update")?;
    require_platform_admin(&user, &scope)?;
    let all = catalog.list_menus().await.map_err(WebError::Internal)?;
    let before = all.iter().find(|m| m.id == id).cloned();
    let Some(existing) = before.clone() else {
        return Err(WebError::NotFound);
    };
    let menu = write.into_record(id.clone(), existing.owner_id.clone(), true);
    validate_menu(&menu, &all).map_err(|e| WebError::BadRequest(e.code().into()))?;
    validate_menu_app_domain(&menu, &all, app_catalog.as_ref())
        .map_err(|e| WebError::BadRequest(e.code().into()))?;
    validate_menu_permission(&menu, published.as_slice())?;
    // Permission codes hang off the node, and a `dir` never grants one: either
    // edit changes the derived set of every role carrying this node.
    let authorization_changed =
        existing.permission != menu.permission || existing.menu_type != menu.menu_type;
    catalog
        .save_menu(menu.clone())
        .await
        .map_err(WebError::Internal)?;
    if authorization_changed {
        resync_menu_holders(&*catalog, &*users, &*inv, &menu.id)
            .await
            .map_err(WebError::Internal)?;
    }
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.menus",
        Some(&menu.id),
        "update",
        serde_json::to_value(&existing).ok(),
        serde_json::to_value(&menu).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": menu })))
}

pub(crate) async fn delete_menu(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(inv): State<SharedInvalidation>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.menu.delete")?;
    require_platform_admin(&user, &scope)?;
    let all = catalog.list_menus().await.map_err(WebError::Internal)?;
    let Some(before) = all.iter().find(|m| m.id == id).cloned() else {
        return Err(WebError::NotFound);
    };
    validate_menu_delete(&before, &all).map_err(|e| WebError::BadRequest(e.code().into()))?;
    // Capture carriers first: the delete strips the node from their `menu_ids`.
    // Menu definitions are global, so carriers can live in any tenant.
    let carriers: Vec<(String, String)> = catalog
        .list_all_roles()
        .await
        .map_err(WebError::Internal)?
        .into_iter()
        .filter(|role| role.menu_ids.iter().any(|menu_id| menu_id == &id))
        // Deployment roles are not held by tenant memberships; their holders are
        // refreshed by the platform-domain path.
        .filter_map(|role| role.tenant_id.clone().map(|tenant| (tenant, role.id)))
        .collect();
    catalog
        .delete_menu(id.clone())
        .await
        .map_err(WebError::Internal)?;
    for (tenant_id, role_id) in &carriers {
        resync_role_holders(&*catalog, &*users, &*inv, tenant_id, role_id)
            .await
            .map_err(WebError::Internal)?;
    }
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.menus",
        Some(&id),
        "delete",
        serde_json::to_value(&before).ok(),
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

pub(crate) async fn reorder_menus(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Json(body): Json<ReorderMenus>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.menu.update")?;
    require_platform_admin(&user, &scope)?;
    catalog
        .reorder_menus(body.parent_id.clone(), body.ordered_ids.clone())
        .await
        .map_err(WebError::BadRequest)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.menus",
        None,
        "reorder",
        None,
        serde_json::to_value(&body).ok(),
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

/// The product branch of `menus_tree`: the product's applications are the whole
/// scope, and the actor's roles decide what remains. No application grant is
/// planted in these fixtures — visibility must not depend on one.
#[cfg(test)]
mod product_scope_tests {
    use super::*;
    use crate::app_catalog::{
        AppCatalog, MemoryAppAccessPolicy, SharedAppAccessPolicy, SharedAppCatalog,
    };
    use crate::catalog::{active_membership, MemoryCatalog, MenuRecord, RoleRecord};
    use crate::product_catalog::{Product, ProductCatalog, ProductRegistry, SharedProductRegistry};
    use crate::tenant::TenantScope;
    use forge_admin_runtime::{ApplicationSurface, ShellIncludes};
    use forge_auth::{CurrentUser, UserAccount, UserStatus};
    use forge_kernel::core::{AttrMap, Identity, SINGLE_TENANT_ID};
    use forge_kernel::module::{ModuleDescriptor, ModuleKind};
    use std::sync::Arc;

    const PRODUCT: &str = "commerce.suite";

    fn apps() -> AppCatalog {
        let descriptors = vec![
            ModuleDescriptor::new("forge.module.system").module_kind(ModuleKind::Platform),
            ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App),
        ];
        let surface = |owner: &str, home: &str, sort: i32| {
            (
                owner.to_string(),
                ApplicationSurface {
                    title: owner.into(),
                    title_i18n: Default::default(),
                    icon: None,
                    sort,
                    home_path: home.into(),
                    includes: ShellIncludes::default(),
                },
            )
        };
        AppCatalog::build(
            &descriptors,
            &[
                surface("forge.module.system", "/dashboard", 900),
                surface("forge.module.mall", "/biz/mall", 10),
            ],
        )
        .expect("apps")
    }

    fn products(apps: &AppCatalog) -> SharedProductRegistry {
        Arc::new(ProductRegistry::from_catalog(
            ProductCatalog::build(
                vec![Product {
                    id: PRODUCT.into(),
                    title: "商城".into(),
                    apps: vec!["forge.app.mall".into()],
                    ..Default::default()
                }],
                apps,
            )
            .expect("products"),
        ))
    }

    /// Product session of tenant `default` holding one tenant role with
    /// `role_menu_ids`. The store holds **no** application grant for the user.
    async fn catalog(role_menu_ids: &[&str]) -> SharedCatalog {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        for (id, menu_type, parent, sort) in [
            ("biz.mall", "dir", None, 10),
            ("mall.orders", "menu", Some("biz.mall"), 1),
            ("crm.customers", "menu", None, 20),
        ] {
            catalog
                .save_menu(MenuRecord {
                    id: id.into(),
                    parent_id: parent.map(str::to_string),
                    title: id.into(),
                    menu_type: menu_type.into(),
                    sort,
                    owner_id: Some(if id.starts_with("crm") {
                        "forge.module.crm".into()
                    } else {
                        "forge.module.mall".to_string()
                    }),
                    ..Default::default()
                })
                .await
                .unwrap();
        }
        catalog
            .save_role(RoleRecord {
                id: "t1-ops".into(),
                tenant_id: Some(SINGLE_TENANT_ID.into()),
                name: "运营".into(),
                menu_ids: role_menu_ids.iter().map(|id| (*id).to_string()).collect(),
                ..Default::default()
            })
            .await
            .unwrap();
        catalog
            .save_membership(active_membership(
                "u1",
                SINGLE_TENANT_ID,
                vec!["t1-ops".into()],
                None,
            ))
            .await
            .unwrap();
        catalog
    }

    fn actor() -> CurrentUser {
        let mut attrs = AttrMap::new();
        attrs.insert("tenant", SINGLE_TENANT_ID);
        CurrentUser {
            session_id: "s1".into(),
            user: UserAccount {
                id: "u1".into(),
                username: "u1".into(),
                password: "x".into(),
                status: UserStatus::Active,
                permissions: Vec::new(),
                perm_version: 1,
                deleted: false,
                attrs: attrs.clone(),
                allowed_entries: vec![],
                locale: "zh-CN".into(),
                is_super_admin: false,
            },
            identity: Identity {
                user_id: Some("u1".into()),
                entry: None,
                attrs,
                perm_version: 1,
            },
            tenant: forge_auth::TenantBinding::single_default(),
            app_key: Some("forge.app.mall".into()),
            product_id: Some(PRODUCT.into()),
        }
    }

    async fn tree(catalog: SharedCatalog) -> Value {
        let apps = apps();
        let products = products(&apps);
        let shell = Arc::new(crate::ShellResolver::new(
            Arc::new(crate::AppShellIndex::default()),
            products.clone(),
            catalog.clone(),
            TenantScope::Single,
            std::time::Duration::from_secs(60),
        ));
        let out = menus_tree(
            actor(),
            State(catalog),
            State(Arc::new(TenantScope::Single) as SharedTenantScope),
            State(Arc::new(apps) as SharedAppCatalog),
            State(Arc::new(MemoryAppAccessPolicy(false)) as SharedAppAccessPolicy),
            State(shell),
            State(products),
            Query(BTreeMap::<String, String>::new()),
        )
        .await
        .unwrap();
        assert!(
            out.0["app_key"].is_null(),
            "the product branch must run, not the legacy `?app=` fallback"
        );
        out.0
    }

    fn ids(nodes: &[Value]) -> Vec<String> {
        nodes
            .iter()
            .map(|node| node["id"].as_str().unwrap().to_string())
            .collect()
    }

    /// Role-granted mall menus are visible although the account holds no
    /// application grant; menus of applications outside the product never are.
    #[tokio::test]
    async fn product_applications_scope_the_tree_without_any_application_grant() {
        let out = tree(catalog(&["biz.mall", "mall.orders"]).await).await;
        let roots = out["data"].as_array().unwrap();
        assert_eq!(ids(roots), vec!["biz.mall".to_string()], "{out}");
        assert_eq!(
            ids(roots[0]["children"].as_array().unwrap()),
            vec!["mall.orders".to_string()],
            "{out}"
        );
    }

    /// RBAC still narrows the product scope: a role that does not list the node
    /// hides it, and a grant of a node the product does not ship is invisible.
    #[tokio::test]
    async fn roles_still_narrow_the_product_tree() {
        let out = tree(catalog(&["biz.mall", "crm.customers"]).await).await;
        let roots = out["data"].as_array().unwrap();
        assert_eq!(ids(roots), vec!["biz.mall".to_string()], "{out}");
        assert!(
            roots[0]["children"].as_array().unwrap().is_empty(),
            "only the granted directory survives: {out}"
        );
    }
}
