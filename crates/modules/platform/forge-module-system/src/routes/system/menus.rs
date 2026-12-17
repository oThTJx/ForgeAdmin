use super::*;

use crate::app_catalog::{filter_menus_by_apps, resolve_menu_app_key, resolve_menu_owner_id};
use crate::product_catalog::ProductMenuMode;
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
/// Menu **definitions** stay global; visibility is
/// `definitions ∩ product applications ∩ bound membership's role menu_ids`
/// (ADR-030 §4, ADR-031 §4.2). The product is the whole navigation scope: its
/// own menu ceiling and the actor's roles decide. A session without a product
/// fails closed (`product_selection_required`).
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
    let Some(product) = user
        .product_id
        .as_deref()
        .and_then(|id| product_catalog.get(id))
    else {
        // A session without a product has no navigation scope; the client must
        // enter through the product picker.
        return Err(WebError::Forbidden(
            crate::routes::PRODUCT_SELECTION_REQUIRED.into(),
        ));
    };
    let listed = catalog.list_menus().await.map_err(WebError::Internal)?;
    let by_id: HashMap<String, crate::catalog::MenuRecord> = listed
        .iter()
        .map(|menu| (menu.id.clone(), menu.clone()))
        .collect();
    // The product definition is the whole navigation scope: every application it
    // ships, shaped by its explicit ceiling and the tenant's Hosted features. What
    // an actor sees inside the scope stays a role (`menu_ids` / permission)
    // decision, applied by `authorized_menu_tree` below.
    let app_keys: BTreeSet<String> = product.apps.iter().cloned().collect();
    let mut primary = filter_menus_by_apps(listed.clone(), &app_keys, app_catalog.as_ref());
    if product.menu_mode == ProductMenuMode::Explicit {
        // Leaves are configured in the product; the ceiling also carries their
        // button subtree (grant targets, never rendered) and ancestor
        // directories or the tree builder drops the leaves.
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
            // Ownership follows the ancestor chain, exactly like the product
            // ceiling ([`crate::role_product::product_menus`]): an owner-less
            // button authored under a hosted page inherits that page's module, so
            // it is dropped with it. Reading the raw column would leak a hosted
            // module's nodes into a shell that does not install it.
            match resolve_menu_owner_id(
                menu.id.as_str(),
                menu.owner_id.as_deref(),
                menu.parent_id.as_deref(),
                &by_id,
            ) {
                Some(owner) => {
                    !shell_resolver.is_hosted_owner(&owner) || features_union.contains(&owner)
                }
                None => true,
            }
        })
        .collect();
    // The role editor grants **stored** menu rows: the shell projection below
    // adds display-only synthetic embed nodes that no role can reference, so the
    // role ceiling is captured before projection.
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
            let mut tree = authorized_menu_tree(&user.user.permissions, &granted, wildcard, all);
            annotate_app_keys(&mut tree, &by_id, app_catalog.as_ref());
            crate::menu_projection::drop_empty_synthetic_dirs(&mut tree);
            tree
        }
        MenuTreePurpose::Role => grantable_menu_tree(&user, role_ceiling),
    };
    Ok(Json(json!({
        "data": data,
        "product_id": user.product_id,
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
        None => Ok((
            BTreeSet::new(),
            crate::tenant::is_super_admin_actor(user),
        )),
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
            platform_domain || !crate::platform_only_menus::is_platform_only_menu(&menu.id)
        })
        .filter(|menu| {
            menu.permission.as_deref().is_none_or(|code| {
                permissions_grant(user.user.permissions.iter().map(String::as_str), code)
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

#[cfg_attr(not(feature = "platform-console"), allow(dead_code))]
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
        "update",
        serde_json::to_value(&existing).ok(),
        serde_json::to_value(&menu).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": menu })))
}

#[cfg_attr(not(feature = "platform-console"), allow(dead_code))]
pub(crate) async fn delete_menu(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(inv): State<SharedInvalidation>,
    State(products): State<crate::SharedProductRegistry>,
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
    // Menu definitions are global and roles live in both identity domains, so a
    // carrier is refreshed in its **own** domain after the write — a deployment
    // role through its platform memberships, a tenant role through its tenant's.
    let carriers: Vec<RoleRecord> = catalog
        .list_all_roles()
        .await
        .map_err(WebError::Internal)?
        .into_iter()
        .filter(|role| role.menu_ids.iter().any(|menu_id| menu_id == &id))
        .collect();
    catalog
        .delete_menu(id.clone())
        .await
        .map_err(WebError::Internal)?;
    for role in &carriers {
        match role.tenant_id.as_deref() {
            Some(tenant_id) => {
                resync_role_holders(&*catalog, &*users, &*inv, tenant_id, &role.id)
                    .await
                    .map_err(WebError::Internal)?;
            }
            None => {
                crate::authz_sync::resync_platform_role_holders(
                    &*catalog, &*users, &*inv, &role.id,
                )
                .await
                .map_err(WebError::Internal)?;
            }
        }
    }
    // A product's system role carries the node in its derived ceiling, so every
    // product is re-derived: the deleted node is gone from the menu set, the
    // ceiling therefore no longer contains it, and the row (system roles and
    // clamped business roles alike) plus its holders are re-materialized. Menus
    // are rare configuration, so the unconditional, idempotent sweep is cheaper
    // than tracking which products could have carried the node.
    products
        .ensure_fresh(std::time::Duration::from_secs(5))
        .await
        .map_err(WebError::Internal)?;
    let snapshot = products.snapshot();
    for product in snapshot.entries() {
        crate::role_product::sync_product_system_roles(
            &*catalog,
            &*users,
            &*inv,
            products.apps(),
            products.hosted(),
            product,
        )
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

/// The product branch of `menus_tree`: the product's applications are the whole
/// scope, and the actor's roles decide what remains. No application grant is
/// planted in these fixtures — visibility must not depend on one.
#[cfg(test)]
mod product_scope_tests {    use super::*;
    use crate::app_catalog::{AppCatalog, SharedAppCatalog};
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

    /// Product that also ships the platform application — the shape of a business
    /// product whose scope carries operator surfaces. Its **ceiling** holds
    /// menus a tenant role may never be granted.
    fn operator_products(apps: &AppCatalog) -> SharedProductRegistry {
        Arc::new(ProductRegistry::from_catalog(
            ProductCatalog::build(
                vec![Product {
                    id: PRODUCT.into(),
                    title: "商城".into(),
                    apps: vec!["forge.app.platform".into(), "forge.app.mall".into()],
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
            product_id: Some(PRODUCT.into()),
        }
    }

    /// Tenant administrator: every code of the product (plus one of an
    /// application it does not ship), the platform-only ones excepted — the save
    /// path refuses those for a tenant role.
    fn tenant_admin() -> CurrentUser {
        let mut user = actor();
        user.user.permissions = [
            "system.user.access",
            "system.user.create",
            "mall.access",
            "mall.order.refund",
            "crm.access",
        ]
        .iter()
        .map(|code| (*code).to_string())
        .collect();
        user
    }

    /// Tenant operator holding one page code and no button code.
    fn tenant_operator() -> CurrentUser {
        let mut user = actor();
        user.user.permissions = vec!["system.user.access".into()];
        user
    }

    /// Unscoped platform operator: globally bound, `*` held.
    fn platform_operator() -> CurrentUser {
        let mut user = actor();
        user.tenant = forge_auth::TenantBinding::Global;
        user.user.is_super_admin = true;
        user.user.permissions = vec!["*".into()];
        user
    }

    /// One call of the route: session, product, and raw query parameters.
    async fn tree_call(
        catalog: SharedCatalog,
        products: SharedProductRegistry,
        user: CurrentUser,
        params: &[(&str, &str)],
    ) -> Result<Value, WebError> {
        let apps = apps();
        let shell = Arc::new(crate::ShellResolver::new(
            Arc::new(crate::AppShellIndex::default()),
            products.clone(),
            catalog.clone(),
            TenantScope::Single,
            std::time::Duration::from_secs(60),
        ));
        let params: BTreeMap<String, String> = params
            .iter()
            .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
            .collect();
        let out = menus_tree(
            user,
            State(catalog),
            State(Arc::new(TenantScope::Single) as SharedTenantScope),
            State(Arc::new(apps) as SharedAppCatalog),
            State(shell),
            State(products),
            Query(params),
        )
        .await?;
        Ok(out.0)
    }

    /// Navigation reply of the mall-only product (no `purpose`).
    async fn tree(catalog: SharedCatalog) -> Value {
        let apps = apps();
        tree_call(catalog, products(&apps), actor(), &[])
            .await
            .unwrap()
    }

    /// The product is the only session scope: no product means no navigation.
    #[tokio::test]
    async fn menus_require_a_product_binding() {
        let apps = apps();
        let products = products(&apps);
        let shell = Arc::new(crate::ShellResolver::new(
            Arc::new(crate::AppShellIndex::default()),
            products.clone(),
            catalog(&["biz.mall"]).await,
            TenantScope::Single,
            std::time::Duration::from_secs(60),
        ));
        let mut unbound = actor();
        unbound.product_id = None;
        let err = menus_tree(
            unbound,
            State(catalog(&["biz.mall"]).await),
            State(Arc::new(TenantScope::Single) as SharedTenantScope),
            State(Arc::new(apps) as SharedAppCatalog),
            State(shell),
            State(products),
            Query(BTreeMap::new()),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, WebError::Forbidden(ref code) if code == crate::routes::PRODUCT_SELECTION_REQUIRED),
            "{err:?}"
        );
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

    /// Product of the role-editor fixtures: pages, their grant buttons, one
    /// platform-only page and one page of an application the product does not
    /// ship. A tenant role lists the whole product except the platform-only node.
    async fn role_catalog() -> SharedCatalog {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        for (id, menu_type, parent, owner, permission) in [
            ("system", "dir", None, "forge.module.system", None),
            (
                "system.users",
                "menu",
                Some("system"),
                "forge.module.system",
                Some("system.user.access"),
            ),
            (
                "button:system.user.create",
                "button",
                Some("system.users"),
                "forge.module.system",
                Some("system.user.create"),
            ),
            (
                "system.tenants",
                "menu",
                Some("system"),
                "forge.module.system",
                Some("system.tenant.access"),
            ),
            (
                "mall.orders",
                "menu",
                None,
                "forge.module.mall",
                Some("mall.access"),
            ),
            (
                "button:mall.order.refund",
                "button",
                Some("mall.orders"),
                "forge.module.mall",
                Some("mall.order.refund"),
            ),
            (
                "crm.customers",
                "menu",
                None,
                "forge.module.crm",
                Some("crm.access"),
            ),
        ] {
            catalog
                .save_menu(MenuRecord {
                    id: id.into(),
                    parent_id: parent.map(str::to_string),
                    title: id.into(),
                    menu_type: menu_type.into(),
                    permission: permission.map(str::to_string),
                    owner_id: Some(owner.into()),
                    ..Default::default()
                })
                .await
                .unwrap();
        }
        catalog
            .save_role(RoleRecord {
                id: "t1-admin".into(),
                tenant_id: Some(SINGLE_TENANT_ID.into()),
                name: "管理员".into(),
                menu_ids: [
                    "system",
                    "system.users",
                    "button:system.user.create",
                    "mall.orders",
                    "button:mall.order.refund",
                ]
                .iter()
                .map(|id| (*id).to_string())
                .collect(),
                ..Default::default()
            })
            .await
            .unwrap();
        catalog
            .save_membership(active_membership(
                "u1",
                SINGLE_TENANT_ID,
                vec!["t1-admin".into()],
                None,
            ))
            .await
            .unwrap();
        catalog
    }

    fn tree_ids(nodes: &[Value]) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for node in nodes {
            out.insert(node["id"].as_str().unwrap().to_string());
            if let Some(children) = node["children"].as_array() {
                out.extend(tree_ids(children));
            }
        }
        out
    }

    fn id_set(value: &Value) -> BTreeSet<String> {
        tree_ids(value["data"].as_array().unwrap())
    }

    /// The role editor needs the grant targets, buttons included: an actor
    /// holding a button's code sees the button, even though navigation never
    /// renders one. Menus outside the product ceiling stay excluded.
    #[tokio::test]
    async fn role_tree_carries_buttons_the_actor_holds() {
        let apps = apps();
        let out = tree_call(
            role_catalog().await,
            operator_products(&apps),
            tenant_admin(),
            &[("purpose", "role")],
        )
        .await
        .unwrap();
        let expected: BTreeSet<String> = [
            "system",
            "system.users",
            "button:system.user.create",
            "mall.orders",
            "button:mall.order.refund",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        assert_eq!(id_set(&out), expected, "{out}");
        assert!(
            !id_set(&out).contains("crm.customers"),
            "a menu outside the product ceiling is never offered, even when its code is held: {out}"
        );
    }

    /// The save-side rule (`validate_role_grants`) is the filter: a node carrying
    /// a code the actor does not hold cannot be granted, so it is not offered.
    /// Directories and permission-less nodes stay as structure.
    #[tokio::test]
    async fn role_tree_hides_nodes_the_actor_cannot_grant() {
        let apps = apps();
        let out = tree_call(
            role_catalog().await,
            operator_products(&apps),
            tenant_operator(),
            &[("purpose", "role")],
        )
        .await
        .unwrap();
        let expected: BTreeSet<String> = ["system", "system.users"]
            .into_iter()
            .map(str::to_string)
            .collect();
        assert_eq!(id_set(&out), expected, "{out}");
    }

    /// A tenant role can never carry a platform-only menu
    /// (`validate_tenant_menu_grants`), so the tenant editor must not offer one —
    /// the product ceiling alone would, because it also ships the platform
    /// application.
    #[tokio::test]
    async fn role_tree_drops_platform_only_menus_for_a_tenant_actor() {
        let apps = apps();
        let out = tree_call(
            role_catalog().await,
            operator_products(&apps),
            tenant_admin(),
            &[("purpose", "role")],
        )
        .await
        .unwrap();
        let ids = id_set(&out);
        assert!(!ids.contains("system.tenants"), "{out}");
        assert!(ids.contains("system.users"), "{out}");

        // The same ceiling served to the deployment console does list it.
        let platform = tree_call(
            role_catalog().await,
            operator_products(&apps),
            platform_operator(),
            &[("purpose", "role")],
        )
        .await
        .unwrap();
        assert!(id_set(&platform).contains("system.tenants"), "{platform}");
    }

    /// The shell projection adds display-only `shell.embed.*` directories. No
    /// role may reference them (they are not stored menu rows), so the role
    /// editor's ceiling is the pre-projection set.
    #[tokio::test]
    async fn role_tree_excludes_projection_synthetic_nodes() {
        let apps = apps();
        let products = operator_products(&apps);
        let view = crate::AppShellView {
            app_key: "forge.app.platform".into(),
            packs: vec![crate::ShellPackProjection {
                pack_id: "staff".into(),
                title: "Staff".into(),
                title_i18n: Default::default(),
                sort: 0,
                menu_ids: vec!["system.users".into()],
                route_prefixes: vec!["/admin/users".into()],
                required: false,
            }],
            projected_menu_ids: vec!["system.users".into()],
            own_route_prefixes: vec!["/admin".into()],
            hosted_route_prefixes: Vec::new(),
            allowed_route_prefixes: vec!["/admin".into(), "/admin/users".into()],
        };
        let shell = Arc::new(crate::ShellResolver::new(
            Arc::new(crate::AppShellIndex::from_views(vec![view])),
            products.clone(),
            role_catalog().await,
            TenantScope::Single,
            std::time::Duration::from_secs(60),
        ));
        let role_params: BTreeMap<String, String> =
            [("purpose".to_string(), "role".to_string())].into_iter().collect();
        let out = menus_tree(
            tenant_admin(),
            State(role_catalog().await),
            State(Arc::new(TenantScope::Single) as SharedTenantScope),
            State(Arc::new(apps) as SharedAppCatalog),
            State(shell),
            State(products),
            Query(role_params),
        )
        .await
        .unwrap();
        let role_ids = id_set(&out.0);
        assert!(
            !role_ids.iter().any(|id| id.starts_with("shell.embed.")),
            "synthetic projection dirs are not grant targets: {out:?}"
        );
        assert!(role_ids.contains("system.users"), "{out:?}");
        assert!(role_ids.contains("button:system.user.create"), "{out:?}");
    }

    /// Navigation is untouched: no `purpose` and `purpose=nav` agree, buttons are
    /// stripped and RBAC still narrows to the actor's roles.
    #[tokio::test]
    async fn navigation_purpose_still_strips_buttons() {
        let apps = apps();
        let products = operator_products(&apps);
        let implicit = tree_call(role_catalog().await, products.clone(), tenant_admin(), &[])
            .await
            .unwrap();
        let explicit = tree_call(
            role_catalog().await,
            products,
            tenant_admin(),
            &[("purpose", "nav")],
        )
        .await
        .unwrap();
        assert_eq!(implicit, explicit, "purpose=nav must mean the default reply");

        let ids = id_set(&implicit);
        assert!(ids.contains("system.users"), "{implicit}");
        assert!(
            !ids.iter().any(|id| id.starts_with("button:")),
            "navigation never renders a button: {implicit}"
        );
        // The actor's tenant role does not list the platform-only page.
        assert!(!ids.contains("system.tenants"), "{implicit}");
    }

    /// A hosted module the product does not install must never leak its menus,
    /// and an owner-less node inherits the ownership of its ancestor — the
    /// product ceiling resolves ownership exactly the same way. Single mode
    /// entitles every hosted module by construction, so the check is pinned in
    /// the multi-mode shell, where features follow the tenant's assignment.
    #[tokio::test]
    async fn owner_less_hosted_nodes_follow_their_ancestor_out_of_the_shell() {
        use crate::catalog::{active_membership, TenantRecord, TenantStatus};
        use crate::product_catalog::{HostedFeatures, ProductRegistry};
        let descriptors = vec![
            ModuleDescriptor::new("forge.module.system").module_kind(ModuleKind::Platform),
            ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App),
            ModuleDescriptor::new("forge.module.distribution")
                .module_kind(ModuleKind::Hosted)
                .hosted_by(["forge.module.mall"]),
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
        let apps = Arc::new(
            AppCatalog::build(
                &descriptors,
                &[
                    surface("forge.module.system"),
                    surface("forge.module.mall"),
                ],
            )
            .expect("apps"),
        );
        let hosted = HostedFeatures::build(&descriptors, &apps).expect("hosted features");
        let catalog: SharedCatalog = MemoryCatalog::shared();
        for (id, menu_type, parent, owner) in [
            ("biz.mall", "dir", None, Some("forge.module.mall")),
            ("mall.orders", "menu", Some("biz.mall"), Some("forge.module.mall")),
            (
                "dist.referrals",
                "menu",
                Some("biz.mall"),
                Some("forge.module.distribution"),
            ),
            // Owner-less node authored under the hosted page: it belongs to the
            // hosted module through its ancestor.
            ("dist.inbox", "menu", Some("dist.referrals"), None),
        ] {
            catalog
                .save_menu(MenuRecord {
                    id: id.into(),
                    parent_id: parent.map(str::to_string),
                    title: id.into(),
                    menu_type: menu_type.into(),
                    owner_id: owner.map(str::to_string),
                    ..Default::default()
                })
                .await
                .unwrap();
        }
        catalog
            .update_tenant_with_products(
                TenantRecord {
                    id: "t1".into(),
                    name: "t1".into(),
                    status: TenantStatus::Active,
                    description: None,
                    created_at: 1,
                    updated_at: 1,
                },
                vec![PRODUCT.to_string()],
            )
            .await
            .unwrap();
        // The tenant role grants every node, the hosted ones included.
        catalog
            .save_role(RoleRecord {
                id: "t1-ops".into(),
                tenant_id: Some("t1".into()),
                name: "运营".into(),
                menu_ids: ["biz.mall", "mall.orders", "dist.referrals", "dist.inbox"]
                    .iter()
                    .map(|id| (*id).to_string())
                    .collect(),
                ..Default::default()
            })
            .await
            .unwrap();
        catalog
            .save_membership(active_membership("u1", "t1", vec!["t1-ops".into()], None))
            .await
            .unwrap();
        let products: SharedProductRegistry = Arc::new(
            ProductRegistry::load(
                catalog.clone(),
                apps.clone(),
                Arc::new(crate::AppShellIndex::default()),
                hosted,
                vec![Product {
                    id: PRODUCT.into(),
                    title: "商城".into(),
                    apps: vec!["forge.app.mall".into()],
                    ..Default::default()
                }],
            )
            .await
            .expect("products"),
        );
        let shell = Arc::new(crate::ShellResolver::new(
            Arc::new(crate::AppShellIndex::default()),
            products.clone(),
            catalog.clone(),
            TenantScope::Multi,
            std::time::Duration::from_secs(60),
        ));
        let mut user = actor();
        user.tenant = forge_auth::TenantBinding::tenant("t1");
        user.user.attrs.insert("tenant", "t1");
        user.identity.attrs = user.user.attrs.clone();

        let mut trees = Vec::new();
        for purpose in ["nav", "role"] {
            let params: BTreeMap<String, String> = [("purpose".to_string(), purpose.to_string())]
                .into_iter()
                .collect();
            let out = menus_tree(
                user.clone(),
                State(catalog.clone()),
                State(Arc::new(TenantScope::Multi) as SharedTenantScope),
                State(apps.clone() as SharedAppCatalog),
                State(shell.clone()),
                State(products.clone()),
                Query(params),
            )
            .await
            .unwrap();
            let ids = id_set(&out.0);
            assert!(
                ids.contains("biz.mall") && ids.contains("mall.orders"),
                "{purpose}: the mall application stays: {out:?}"
            );
            assert!(
                !ids.contains("dist.referrals") && !ids.contains("dist.inbox"),
                "{purpose}: a hosted module the product does not install is out of both \
                 the navigation and the grant targets: {out:?}"
            );
            trees.push(ids);
        }
        assert_eq!(
            trees[0], trees[1],
            "both purposes serve the same hosted-filtered tree"
        );
    }

    /// An unknown `purpose` fails closed: the route answers a 400 instead of
    /// silently serving navigation (a role editor would then think it read its
    /// grant targets).
    #[tokio::test]
    async fn unknown_purpose_is_rejected() {
        let apps = apps();
        for purpose in ["admin", "", "Role", "roles"] {
            let err = tree_call(
                role_catalog().await,
                operator_products(&apps),
                tenant_admin(),
                &[("purpose", purpose)],
            )
            .await
            .unwrap_err();
            assert!(
                matches!(err, WebError::BadRequest(ref code) if code == MENU_TREE_PURPOSE_INVALID),
                "{purpose:?}: {err:?}"
            );
        }
    }
}
