use super::*;

use crate::app_catalog::{resolve_menu_app_key, resolve_menu_owner_id};
use forge_kernel::core::permissions_grant;
use std::collections::HashMap;

pub(crate) async fn list_permission_codes(
    user: CurrentUser,
    State(codes): State<SharedPermissionCodes>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.access")?;
    Ok(Json(json!({ "data": codes.as_slice() })))
}

#[cfg_attr(not(feature = "platform-console"), allow(dead_code))]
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

/// Machine-readable code for a `purpose` value this route does not serve.
const MENU_TREE_PURPOSE_INVALID: &str = "menu_tree_purpose_invalid";

/// What the caller wants out of `GET /admin/menus/tree`.
///
/// Both purposes build the **same** product ceiling; they differ only in how the
/// nodes inside it are narrowed. Fail closed: an unknown value is a `400`, never
/// a silent fall back to navigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MenuTreePurpose {
    /// Navigation: buttons stripped, RBAC (`menu_ids` ∩ permission) applied.
    Nav,
    /// Role editor: every node type (dir / menu / link / button) the actor may
    /// **grant** — no RBAC `menu_ids` narrowing, because the editor exists to
    /// edit a role that is not the actor's own.
    Role,
}

impl MenuTreePurpose {
    fn parse(params: &BTreeMap<String, String>) -> Result<Self, WebError> {
        match params.get("purpose").map(String::as_str) {
            None | Some("nav") => Ok(Self::Nav),
            Some("role") => Ok(Self::Role),
            Some(_) => Err(WebError::BadRequest(MENU_TREE_PURPOSE_INVALID.into())),
        }
    }
}

/// Menu forest of the session: navigation by default, the role editor's grant
/// targets with `purpose=role`.
///
/// Triple-shell ceilings (design §4.3):
/// - control → `expand(base) ∪ expand(control)`
/// - tenant_base → `expand(base)`
/// - product → `expand(base) ∪ expand(caps(P))` (+ Hosted feature gate)
///
/// `purpose=role` serves the role editor from the same ceiling and returns the
/// grant targets instead of the actor's own navigation (see
/// [`grantable_menu_tree`]).
pub(crate) async fn menus_tree(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(scope): State<SharedTenantScope>,
    State(app_catalog): State<crate::app_catalog::SharedAppCatalog>,
    State(shell_resolver): State<crate::SharedShellResolver>,
    State(products): State<crate::SharedProductRegistry>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Result<Json<Value>, WebError> {
    // Reject a bad purpose before any store or catalog work.
    let purpose = MenuTreePurpose::parse(&params)?;
    let tenant = match &user.tenant {
        forge_auth::TenantBinding::Tenant { tenant_id } => Some(tenant_id.as_str()),
        forge_auth::TenantBinding::Global => None,
    };
    products
        .ensure_fresh(std::time::Duration::from_secs(5))
        .await
        .map_err(WebError::Internal)?;
    let product_catalog = products.snapshot();
    let (shell_scope, product) = match (&user.tenant, user.product_id.as_deref()) {
        (forge_auth::TenantBinding::Global, _) => (crate::tenant_rbac::ShellScope::Control, None),
        (forge_auth::TenantBinding::Tenant { .. }, None) => {
            (crate::tenant_rbac::ShellScope::TenantBase, None)
        }
        (forge_auth::TenantBinding::Tenant { .. }, Some(product_id)) => {
            let Some(product) = product_catalog.get(product_id) else {
                return Err(WebError::Forbidden(
                    crate::routes::PRODUCT_SCOPE_DENIED.into(),
                ));
            };
            (
                crate::tenant_rbac::ShellScope::Product,
                Some(product.clone()),
            )
        }
    };
    let listed = catalog.list_menus().await.map_err(WebError::Internal)?;
    let by_id: HashMap<String, crate::catalog::MenuRecord> = listed
        .iter()
        .map(|menu| (menu.id.clone(), menu.clone()))
        .collect();
    let capability_ids = product
        .as_ref()
        .map(|p| p.capability_menu_ids.as_slice())
        .unwrap_or(&[]);
    let allowed = crate::tenant_rbac::ceiling(shell_scope, &listed, capability_ids);
    let primary: Vec<crate::catalog::MenuRecord> = listed
        .iter()
        .filter(|menu| allowed.contains(&menu.id))
        .cloned()
        .collect();
    // Feature / Hosted entitlement resolves across platform + product apps.
    // Pack projection uses product apps only in the product shell so a later
    // platform projection cannot overwrite pack reparenting (shell.embed.*).
    let mut resolve_keys: BTreeSet<String> = BTreeSet::new();
    resolve_keys.insert(crate::PLATFORM_APP_KEY.to_string());
    if let Some(product) = product.as_ref() {
        resolve_keys.extend(product.apps.iter().cloned());
    }
    let project_keys: BTreeSet<String> = match shell_scope {
        crate::tenant_rbac::ShellScope::Product => product
            .as_ref()
            .map(|p| p.apps.iter().cloned().collect())
            .unwrap_or_default(),
        crate::tenant_rbac::ShellScope::Control | crate::tenant_rbac::ShellScope::TenantBase => {
            BTreeSet::from([crate::PLATFORM_APP_KEY.to_string()])
        }
    };
    let mut features_union: BTreeSet<String> = BTreeSet::new();
    let mut views = Vec::new();
    for app_key in &resolve_keys {
        let resolved = shell_resolver
            .resolve(tenant, app_key)
            .await
            .map_err(WebError::Internal)?;
        features_union.extend(resolved.features.iter().cloned());
        if project_keys.contains(app_key) {
            views.push(resolved.view);
        }
    }
    if let Some(product) = product.as_ref() {
        features_union.extend(product.features.iter().cloned());
    }
    let primary: Vec<crate::catalog::MenuRecord> = primary
        .into_iter()
        .filter(|menu| {
            // Ownership follows the ancestor chain, exactly like the product
            // ceiling: an owner-less
            // button authored under a hosted page inherits that page's module, so
            // it is dropped with it. Reading the raw column would leak a hosted
            // module's nodes into a shell that does not install it.
            match resolve_menu_owner_id(
                menu.id.as_str(),
                menu.owner_id.as_deref(),
                menu.parent_id.as_deref(),
                &by_id,
            ) {
                Some(owner) if shell_resolver.is_hosted_owner(&owner) => match shell_scope {
                    // Hosted control pages: compiled + platform host → visible
                    // without a product feature selection.
                    crate::tenant_rbac::ShellScope::Control => {
                        (menu.surface == crate::MenuSurface::Control
                            && shell_resolver.hosted_platform_hosts(&owner))
                            || features_union.contains(&owner)
                    }
                    crate::tenant_rbac::ShellScope::Product => features_union.contains(&owner),
                    crate::tenant_rbac::ShellScope::TenantBase => false,
                },
                _ => true,
            }
        })
        .collect();
    // The role editor grants **stored** menu rows from the shell ceiling
    // (control = base∪control, no capability; tenant_base/product as above).
    // Shell projection below adds display-only synthetic embed nodes that no
    // role can reference, so capture the ceiling before projection.
    let role_ceiling = primary.clone();
    let mut merged: BTreeMap<String, crate::catalog::MenuRecord> = BTreeMap::new();
    for view in &views {
        for menu in
            crate::menu_projection::project_shell_menus(primary.clone(), view.as_ref(), &listed)
        {
            merged.insert(menu.id.clone(), menu);
        }
    }
    let all: Vec<crate::catalog::MenuRecord> = merged.into_values().collect();
    let data = match purpose {
        MenuTreePurpose::Nav => {
            let (granted, wildcard) = actor_rbac_scope(&user, catalog.as_ref(), &scope).await?;
            let mut tree = authorized_menu_tree(user.permission_codes(), &granted, wildcard, all);
            annotate_app_keys(&mut tree, &by_id, app_catalog.as_ref());
            crate::menu_projection::drop_empty_synthetic_dirs(&mut tree);
            tree
        }
        MenuTreePurpose::Role => grantable_menu_tree(&user, role_ceiling),
    };
    Ok(Json(json!({
        "data": data,
        "product_id": user.product_id,
        "scope": match shell_scope {
            crate::tenant_rbac::ShellScope::Control => "control",
            crate::tenant_rbac::ShellScope::TenantBase => "tenant_base",
            crate::tenant_rbac::ShellScope::Product => "product",
        },
    })))
}

/// What the actor's own roles grant: the `menu_ids` of the active roles its
/// membership holds, plus whether the super-admin flag stands in for all of
/// them.
///
/// Global (unscoped platform operator) sees every definition; a tenant context
/// resolves against that tenant's membership only.
async fn actor_rbac_scope(
    user: &CurrentUser,
    catalog: &dyn crate::catalog::CatalogStore,
    scope: &SharedTenantScope,
) -> Result<(BTreeSet<String>, bool), WebError> {
    let access = actor_access(user, scope)?;
    match access_filter(access.as_ref()) {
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
            // `*` is the `is_super_admin` flag only: a tenant role widens
            // navigation no further than the nodes it lists.
            let wildcard = crate::tenant::is_super_admin_actor(user);
            Ok((granted, wildcard))
        }
        None => Ok((BTreeSet::new(), crate::tenant::is_super_admin_actor(user))),
    }
}

/// Grant targets of the role editor: the product ceiling minus everything the
/// actor may not grant.
///
/// Two rules, both owned by the save path, shape the set:
/// - **Actor coverage** (`validate_role_grants`): a node that carries a code is
///   grantable only if the actor holds that code (`permissions_grant`; the super
///   admin's `*` covers everything). Permission-less nodes and directories stay
///   — they are structure, not authority.
/// - **Identity domain** (`validate_tenant_menu_grants`): a tenant-domain role
///   can never carry a platform-only menu, so a tenant editor must not offer one.
///
/// No RBAC `menu_ids` narrowing applies: the editor grants nodes the actor's own
/// roles may not list. Buttons are returned as grant targets (they are the whole
/// point of this purpose); the navigation reply strips them.
fn grantable_menu_tree(
    user: &CurrentUser,
    menus: Vec<crate::catalog::MenuRecord>,
) -> Vec<crate::menu_tree::MenuTreeNode> {
    let platform_domain = crate::tenant::is_platform_domain_actor(user);
    let flat: Vec<crate::catalog::MenuRecord> = menus
        .into_iter()
        .filter(|menu| {
            if platform_domain {
                menu.surface != crate::MenuSurface::Capability
            } else {
                menu.surface != crate::MenuSurface::Control
            }
        })
        .filter(|menu| {
            menu.permission.as_deref().is_none_or(|code| {
                permissions_grant(user.permission_codes().iter().map(String::as_str), code)
            })
        })
        .collect();
    let mut tree = build_menu_tree(&flat);
    crate::menu_projection::drop_empty_synthetic_dirs(&mut tree);
    tree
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

pub(crate) async fn permission_tree(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.role.access")?;
    let mut menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    menus.sort_by(|a, b| a.sort.cmp(&b.sort).then_with(|| a.id.cmp(&b.id)));
    Ok(Json(json!({ "data": build_menu_tree(&menus) })))
}

#[cfg_attr(not(feature = "platform-console"), allow(dead_code))]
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
    let surface = write
        .require_surface()
        .map_err(|code| WebError::BadRequest(code.into()))?;
    let all = catalog.list_menus().await.map_err(WebError::Internal)?;
    let id = Uuid::new_v4().to_string();
    let mut menu = write.into_record(id, None, true);
    menu.surface = surface;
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

#[cfg_attr(not(feature = "platform-console"), allow(dead_code))]
pub(crate) async fn save_menu_put(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(app_catalog): State<crate::app_catalog::SharedAppCatalog>,
    State(users): State<SharedUsers>,
    State(inv): State<SharedInvalidation>,
    State(products): State<crate::SharedProductRegistry>,
    State(shell_resolver): State<crate::SharedShellResolver>,
    State(published): State<SharedPermissionCodes>,
    State(scope): State<SharedTenantScope>,
    State(audit): State<SharedAudit>,
    Json(write): Json<MenuWrite>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.menu.update")?;
    require_platform_admin(&user, &scope)?;
    let surface = write
        .require_surface()
        .map_err(|code| WebError::BadRequest(code.into()))?;
    let all = catalog.list_menus().await.map_err(WebError::Internal)?;
    let before = all.iter().find(|m| m.id == id).cloned();
    let Some(existing) = before.clone() else {
        return Err(WebError::NotFound);
    };
    let mut menu = write.into_record(id.clone(), existing.owner_id.clone(), true);
    menu.surface = surface;
    validate_menu(&menu, &all).map_err(|e| WebError::BadRequest(e.code().into()))?;
    validate_menu_app_domain(&menu, &all, app_catalog.as_ref())
        .map_err(|e| WebError::BadRequest(e.code().into()))?;
    validate_menu_permission(&menu, published.as_slice())?;
    // Permission codes hang off the node, and a `dir` never grants one: either
    // edit changes the derived set of every role carrying this node.
    let authorization_changed =
        existing.permission != menu.permission || existing.menu_type != menu.menu_type;
    let surface_to_control = existing.surface != crate::MenuSurface::Control
        && menu.surface == crate::MenuSurface::Control;
    // After the write, the catalog view of this id is the new surface; build the
    // strip set from the post-write menu list so descendants stay attached.
    let mut after = all.clone();
    if let Some(slot) = after.iter_mut().find(|row| row.id == id) {
        *slot = menu.clone();
    } else {
        after.push(menu.clone());
    }
    catalog
        .save_menu(menu.clone())
        .await
        .map_err(WebError::Internal)?;
    if surface_to_control {
        cascade_surface_to_control(
            &*catalog,
            &*users,
            &*inv,
            &products,
            shell_resolver.as_ref(),
            &after,
            &menu.id,
        )
        .await?;
    } else if authorization_changed {
        // The node's id did not move, so no product ceiling changed and no role
        // row needs re-deriving: only the codes derived from this node moved.
        // `resync_menu_holders` re-materializes every role carrying the node —
        // deployment roles through their platform memberships, tenant roles
        // through their tenant's — which is the whole propagation of an edit.
        resync_menu_holders(&*catalog, &*users, &*inv, &menu.id)
            .await
            .map_err(WebError::Internal)?;
    }
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.menus",
        Some(&menu.id),
        if surface_to_control {
            "surface_to_control"
        } else {
            "update"
        },
        serde_json::to_value(&existing).ok(),
        serde_json::to_value(&menu).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": menu })))
}

/// When a menu's surface becomes `control`, drop its structural subtree from
/// every product ceiling and every role grant, then rematerialize holders.
async fn cascade_surface_to_control(
    catalog: &dyn crate::catalog::CatalogStore,
    users: &dyn forge_auth::UserDirectory,
    inv: &dyn forge_kernel::core::SessionInvalidation,
    products: &crate::product_catalog::ProductRegistry,
    shell_resolver: &crate::ShellResolver,
    menus: &[crate::catalog::MenuRecord],
    root_id: &str,
) -> Result<(), WebError> {
    let drop = crate::tenant_rbac::structural_subtree(root_id, menus);
    if drop.is_empty() {
        return Ok(());
    }
    products
        .ensure_fresh(std::time::Duration::from_secs(5))
        .await
        .map_err(WebError::Internal)?;
    let snapshot = products.snapshot();
    for product in snapshot.entries() {
        let next = crate::tenant_rbac::strip_menu_ids(&product.capability_menu_ids, &drop);
        if next.len() == product.capability_menu_ids.len() {
            continue;
        }
        let mut updated = product.clone();
        updated.capability_menu_ids = next;
        products
            .upsert(updated)
            .await
            .map_err(WebError::BadRequest)?;
    }
    let snapshot = products.snapshot();
    let tenants = crate::authz_sync::strip_all_tenant_grants_to_ceiling(
        catalog,
        users,
        inv,
        snapshot.as_ref(),
        menus,
    )
    .await
    .map_err(WebError::Internal)?;
    for tenant_id in tenants {
        crate::authz_sync::revoke_tenant_member_sessions(catalog, inv, tenant_id.as_str())
            .await
            .map_err(WebError::Internal)?;
    }
    shell_resolver.clear();
    Ok(())
}

#[cfg_attr(not(feature = "platform-console"), allow(dead_code))]
pub(crate) async fn delete_menu(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(inv): State<SharedInvalidation>,
    State(products): State<crate::SharedProductRegistry>,
    State(shell_resolver): State<crate::SharedShellResolver>,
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
    let drop = crate::tenant_rbac::structural_subtree(&id, &all);
    catalog
        .delete_menu(id.clone())
        .await
        .map_err(WebError::Internal)?;
    products
        .ensure_fresh(std::time::Duration::from_secs(5))
        .await
        .map_err(WebError::Internal)?;
    let snapshot = products.snapshot();
    for product in snapshot.entries() {
        if !product
            .capability_menu_ids
            .iter()
            .any(|menu_id| drop.contains(menu_id))
        {
            continue;
        }
        let mut updated = product.clone();
        updated.capability_menu_ids =
            crate::tenant_rbac::strip_menu_ids(&product.capability_menu_ids, &drop);
        products
            .upsert(updated)
            .await
            .map_err(WebError::BadRequest)?;
    }
    let after_menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    let snapshot = products.snapshot();
    let tenants = crate::authz_sync::strip_all_tenant_grants_to_ceiling(
        catalog.as_ref(),
        users.as_ref(),
        inv.as_ref(),
        snapshot.as_ref(),
        &after_menus,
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
        "system.menus",
        Some(&id),
        "delete",
        serde_json::to_value(&before).ok(),
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

#[cfg_attr(not(feature = "platform-console"), allow(dead_code))]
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
