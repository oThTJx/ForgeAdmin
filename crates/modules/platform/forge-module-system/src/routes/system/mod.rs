//! System catalog routes: roles, menus, departments, and dictionaries.

use super::{
    page_records, require_any_perm, require_perm, SharedCatalog, SharedInvalidation,
    SharedPermissionCodes, SharedUsers,
};
use crate::authz_sync::{resync_menu_holders, resync_role_holders};
use crate::catalog::{
    DeptRecord, DictItemRecord, DictTypeRecord, MenuRecord, MenuWrite, RoleRecord,
};
use crate::menu_tree::{authorized_menu_tree, build_menu_tree};
use crate::menu_validate::{validate_menu, validate_menu_app_domain, validate_menu_delete};
use crate::role_model::{validate_role_grants, DataScope, RoleStatus};
use crate::tenant::{
    access_filter, access_visible, actor_access, require_platform_admin, resolve_write_tenant,
    SharedTenantScope,
};
use axum::extract::{Path, Query, State};
use axum::Json;
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::CurrentUser;
use forge_web_axum::WebError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

mod depts;
mod dicts;
mod menus;
mod roles;

pub(super) use depts::*;
pub(super) use dicts::*;
pub(super) use menus::*;
pub(super) use roles::*;

/// Machine-readable code for a department parent that does not exist or belongs
/// to another tenant (surfaced as a 400).
const DEPT_PARENT_INVALID: &str = "dept.parent.invalid";

//    roles

/// Server-side role shape rules (the same for create and update).
fn validate_role_shape(role: &RoleRecord) -> Result<(), String> {
    if role.name.trim().is_empty() {
        return Err("role.name.required".into());
    }
    if role.name.chars().count() > 64 {
        return Err("role.name.too_long".into());
    }
    if role.sort < 0 {
        return Err("role.sort.invalid".into());
    }
    if role.data_scope == DataScope::Custom && role.dept_ids.is_empty() {
        return Err("role.scope_depts.required".into());
    }
    if role.data_scope != DataScope::Custom && !role.dept_ids.is_empty() {
        return Err("role.scope_depts.unexpected".into());
    }
    Ok(())
}

/// Scope writes must name real departments and may not exceed the actor.

/// POST creates only: the client may not choose the id (that would let it
/// overwrite an existing role) and `system` / timestamps are server-owned.

//    menus

/// Full menu forest **including buttons**, for the role editor to grant nodes.

/// A menu node's `permission` is a *grant*: holder resync materializes it onto
/// every account holding a role that carries the node, outside
/// `validate_role_grants`. So a node may only publish a code from the catalog;
/// `*` is the `is_super_admin` flag only and is never spelled on a node.
#[cfg_attr(not(feature = "platform-console"), allow(dead_code))]
fn validate_menu_permission(menu: &MenuRecord, published: &[String]) -> Result<(), WebError> {
    let Some(code) = menu.permission.as_deref() else {
        return Ok(());
    };
    if code.trim() == "*" {
        return Err(WebError::BadRequest("menu.permission.invalid".into()));
    }
    if !published.iter().any(|p| p == code) {
        return Err(WebError::BadRequest(format!(
            "menu.permission.unknown:{code}"
        )));
    }
    Ok(())
}

#[cfg_attr(not(feature = "platform-console"), allow(dead_code))]
#[derive(Deserialize, Serialize)]
pub(super) struct ReorderMenus {
    pub parent_id: Option<String>,
    pub ordered_ids: Vec<String>,
}

//    depts

/// A department may only hang under an **existing** parent of its own tenant:
/// the parent link is what the subtree (and therefore every holder's data scope)
/// is resolved from, so a dangling or foreign parent would silently detach a
/// department from its tenant's tree.
///
/// Off mode has no tenants to compare, so only existence is enforced there.

/// Keep the denormalized `dept_scope` attr in sync after tree changes.

#[cfg(test)]
mod role_route_tests {
    use super::*;
    use crate::app_catalog::AppCatalog;
    use crate::catalog::{
        MemoryCatalog, MenuRecord, RoleScope, TenantRecord, TenantStatus, UserTenantMembership,
    };
    use crate::product_catalog::{
        Product, ProductCatalog, ProductMenuMode, ProductMenuScope, ProductRegistry,
        SharedProductRegistry,
    };
    use crate::tenant::{SharedTenantScope, TenantScope};
    use axum::extract::State;
    use forge_admin_runtime::{ApplicationSurface, MemoryAuditLog, SharedAudit, ShellIncludes};
    use forge_auth::{CurrentUser, MemoryUserDirectory, UserAccount, UserStatus};
    use forge_kernel::core::{AttrMap, Identity, NoopSessionInvalidation};
    use forge_kernel::module::{ModuleDescriptor, ModuleKind};
    use std::sync::Arc;

    /// Product of the console session: a role write happens inside one product,
    /// and the tenant domain takes the row's `product_id` from there.
    const SESSION_PRODUCT: &str = "commerce.suite";
    /// Platform console product used by the navigation-tree tests.
    const PLATFORM_PRODUCT: &str = "platform.console";

    fn account(id: &str, permissions: &[&str]) -> UserAccount {
        let mut attrs = AttrMap::new();
        attrs.insert("tenant", forge_kernel::core::SINGLE_TENANT_ID);
        UserAccount {
            id: id.into(),
            username: id.into(),
            password: "x".into(),
            status: UserStatus::Active,
            permissions: permissions.iter().map(|p| (*p).to_string()).collect(),
            perm_version: 1,
            deleted: false,
            attrs,
            allowed_entries: vec![],
            locale: "zh-CN".into(),
            is_super_admin: false,
        }
    }

    fn actor(id: &str, permissions: &[&str], data_scope: Option<&str>) -> CurrentUser {
        let mut attrs = AttrMap::new();
        attrs.insert("tenant", forge_kernel::core::SINGLE_TENANT_ID);
        if let Some(scope) = data_scope {
            attrs.insert(crate::SCOPE_ATTR, scope);
        }
        let mut user = account(id, permissions);
        user.attrs = attrs.clone();
        CurrentUser {
            session_id: "s1".into(),
            user,
            identity: Identity {
                user_id: Some(id.into()),
                entry: None,
                attrs,
                perm_version: 1,
            },

            tenant: forge_auth::TenantBinding::single_default(),
            product_id: None,
        }
    }

    /// Tenant operator inside the console's product context.
    fn tenant_operator(id: &str, permissions: &[&str], data_scope: Option<&str>) -> CurrentUser {
        let mut user = actor(id, permissions, data_scope);
        user.product_id = Some(SESSION_PRODUCT.into());
        user
    }

    fn admin() -> CurrentUser {
        tenant_operator("admin", &["*"], Some("all"))
    }

    /// Unscoped platform operator: writes land in the deployment role domain.
    fn platform_admin() -> CurrentUser {
        let mut user = actor("admin", &["*"], None);
        user.tenant = forge_auth::TenantBinding::Global;
        user.user.is_super_admin = true;
        user
    }

    /// Deployment console operator **without** the super-admin flag: its product
    /// authority is whatever deployment roles its membership lists.
    fn deployment_operator() -> CurrentUser {
        let mut user = actor("deploy", &["*"], None);
        user.tenant = forge_auth::TenantBinding::Global;
        user
    }

    fn scope() -> SharedTenantScope {
        Arc::new(TenantScope::Single)
    }

    fn published() -> SharedPermissionCodes {
        Arc::new(vec![
            "orders.access".to_string(),
            "orders.create".to_string(),
            "orders.read".to_string(),
        ])
    }

    fn audit() -> SharedAudit {
        MemoryAuditLog::shared() as SharedAudit
    }

    fn fixture_apps() -> AppCatalog {
        let descriptors = vec![
            ModuleDescriptor::new("forge.module.system").module_kind(ModuleKind::Platform),
            ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App),
            ModuleDescriptor::new("forge.module.cms").module_kind(ModuleKind::App),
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
                surface("forge.module.cms"),
            ],
        )
        .expect("apps")
    }

    /// Two explicit products: their scope names the menu rows the role tests
    /// grant, so the ceiling is deterministic without an owner on every row.
    fn products() -> SharedProductRegistry {
        let product = |id: &str, app: &str, menus: &[&str]| Product {
            id: id.into(),
            title: id.into(),
            apps: vec![app.into()],
            menu_mode: ProductMenuMode::Explicit,
            menu_scope: vec![ProductMenuScope {
                app_key: app.into(),
                menu_ids: menus.iter().map(|id| (*id).to_string()).collect(),
            }],
            ..Default::default()
        };
        Arc::new(ProductRegistry::from_catalog(
            ProductCatalog::build(
                vec![
                    product(
                        SESSION_PRODUCT,
                        "forge.app.mall",
                        &["orders", "orders.create", "system.tenants"],
                    ),
                    product("content.suite", "forge.app.cms", &["cms.page"]),
                ],
                &fixture_apps(),
            )
            .expect("products"),
        ))
    }

    /// Assign `product_ids` to `tenant_id` (the platform console's own write
    /// path, minus the entitlement recompute).
    async fn assign_products(catalog: &SharedCatalog, tenant_id: &str, product_ids: &[&str]) {
        catalog
            .update_tenant_with_products(
                TenantRecord {
                    id: tenant_id.into(),
                    name: tenant_id.into(),
                    status: TenantStatus::Active,
                    description: None,
                    created_at: 0,
                    updated_at: 0,
                },
                product_ids.iter().map(|id| (*id).to_string()).collect(),
            )
            .await
            .unwrap();
    }

    /// Tenant role-write fixture: the `default` tenant holds the session product.
    async fn role_write_fixture() -> (SharedCatalog, SharedProductRegistry) {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        assign_products(
            &catalog,
            forge_kernel::core::SINGLE_TENANT_ID,
            &[SESSION_PRODUCT],
        )
        .await;
        (catalog, products())
    }

    /// A platform-only node is refused by classification, even though it sits in
    /// the product's explicit scope (the tenant ceiling drops it, the dedicated
    /// code names the reason).
    #[tokio::test]
    async fn tenant_role_cannot_grant_platform_only_menus() {
        let (catalog, products) = role_write_fixture().await;
        let actor = tenant_operator("u1", &["*"], Some("t1"));
        let err = save_role(
            actor,
            State(catalog),
            State(published()),
            State(products),
            State(Arc::new(TenantScope::Multi)),
            State(audit()),
            Json(RoleRecord {
                id: String::new(),
                tenant_id: None,
                name: "越权角色".into(),
                menu_ids: vec!["system.tenants".into()],
                ..Default::default()
            }),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, WebError::BadRequest(ref code) if code.contains("platform_only_menu")),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn platform_role_write_is_deployment_scoped() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let mut admin = actor("admin", &["*"], None);
        admin.tenant = forge_auth::TenantBinding::Global;
        admin.user.is_super_admin = true;
        let out = save_role(
            admin,
            State(catalog.clone()),
            State(published()),
            State(products()),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                id: String::new(),
                tenant_id: None,
                name: "平台运营".into(),
                product_id: Some(SESSION_PRODUCT.into()),
                ..Default::default()
            }),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["scope"], "deployment");
        let roles = catalog.list_platform_roles().await.unwrap();
        assert_eq!(roles.len(), 1);
        assert!(roles[0].tenant_id.is_none());
        // The deployment payload names the product; it is stored as sent.
        assert_eq!(roles[0].product_id.as_deref(), Some(SESSION_PRODUCT));
    }

    /// Deployment role ownership (role-productization design §6): a non-super
    /// operator authors deployment roles only of a product it already holds a
    /// deployment role of. Create and edit share the rule — an edit never moves
    /// the product, so it is the *stored* product that must be held.
    #[tokio::test]
    async fn deployment_role_write_requires_the_product_grant() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        // The actor's only product authority: the deployment role of
        // `commerce.suite`, held through its platform membership.
        catalog
            .save_role(RoleRecord {
                id: crate::role_product::deployment_system_role_id(SESSION_PRODUCT),
                scope: RoleScope::Deployment,
                name: "商城管理员".into(),
                product_id: Some(SESSION_PRODUCT.into()),
                system: true,
                ..Default::default()
            })
            .await
            .unwrap();
        catalog
            .save_membership(UserTenantMembership {
                user_id: "deploy".into(),
                scope: RoleScope::Deployment,
                role_ids: vec![crate::role_product::deployment_system_role_id(
                    SESSION_PRODUCT,
                )],
                ..Default::default()
            })
            .await
            .unwrap();
        let operator = deployment_operator();
        let write = |product: &str, name: &str| RoleRecord {
            name: name.into(),
            product_id: Some(product.into()),
            ..Default::default()
        };

        let err = save_role(
            operator.clone(),
            State(catalog.clone()),
            State(published()),
            State(products()),
            State(scope()),
            State(audit()),
            Json(write("content.suite", "内容运营")),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, WebError::Forbidden(ref code) if code == "product_not_granted"),
            "{err:?}"
        );
        assert!(
            !catalog
                .list_platform_roles()
                .await
                .unwrap()
                .iter()
                .any(|role| role.name == "内容运营"),
            "a refused write stores no role"
        );

        let created = save_role(
            operator.clone(),
            State(catalog.clone()),
            State(published()),
            State(products()),
            State(scope()),
            State(audit()),
            Json(write(SESSION_PRODUCT, "商城运营")),
        )
        .await
        .expect("the held product is authorable");
        assert_eq!(created.0["data"]["product_id"], json!(SESSION_PRODUCT));

        // Edit: the row's stored product decides, and it is one the actor does
        // not hold.
        catalog
            .save_role(RoleRecord {
                id: "content-ops".into(),
                scope: RoleScope::Deployment,
                name: "内容管理".into(),
                product_id: Some("content.suite".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        let err = save_role_put(
            operator.clone(),
            Path("content-ops".into()),
            State(catalog.clone()),
            State(users()),
            State(inv()),
            State(published()),
            State(products()),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                name: "内容管理".into(),
                ..Default::default()
            }),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, WebError::Forbidden(ref code) if code == "product_not_granted"),
            "{err:?}"
        );

        // The super administrator is the deployment root: catalogue-wide.
        let out = save_role(
            platform_admin(),
            State(catalog),
            State(published()),
            State(products()),
            State(scope()),
            State(audit()),
            Json(write("content.suite", "内容根运营")),
        )
        .await
        .expect("the super administrator holds every product");
        assert_eq!(out.0["data"]["product_id"], json!("content.suite"));
    }

    /// A node carried by a **product-derived** system role: the delete has to
    /// reach the derivation, not only the role rows. The derived row drops the
    /// node (the store strips it) and the product is re-derived, so its holders —
    /// a deployment system role is held by a platform membership — never keep the
    /// code of a node that no longer exists.
    #[tokio::test]
    async fn delete_menu_re_derives_the_system_roles_carrying_it() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        catalog
            .save_menu(menu("orders", Some("orders.access")))
            .await
            .unwrap();
        // The console's own product scope names the node, so the derivation —
        // not an operator — is what put it into the system role.
        let registry = products();
        let product = registry
            .snapshot()
            .get(SESSION_PRODUCT)
            .expect("session product")
            .clone();
        let apps = fixture_apps();
        crate::role_product::sync_product_system_roles(
            &*catalog,
            &*users,
            &*inv(),
            &apps,
            &crate::product_catalog::HostedFeatures::default(),
            &product,
        )
        .await
        .unwrap();
        let system_role = crate::role_product::deployment_system_role_id(SESSION_PRODUCT);
        assert_eq!(
            catalog
                .get_platform_role(system_role.clone())
                .await
                .unwrap()
                .expect("derived deployment role")
                .menu_ids,
            vec!["orders".to_string()],
            "fixture: the derivation carries the node"
        );
        users.save(account("p1", &["orders.access"])).await.unwrap();
        catalog
            .save_membership(UserTenantMembership {
                user_id: "p1".into(),
                scope: RoleScope::Deployment,
                role_ids: vec![system_role.clone()],
                ..Default::default()
            })
            .await
            .unwrap();
        crate::authz_sync::resync_platform_role_holders(&*catalog, &*users, &*inv(), &system_role)
            .await
            .unwrap();
        assert_eq!(
            users.find_by_id("p1").await.unwrap().unwrap().permissions,
            vec!["orders.access".to_string()],
            "fixture: the holder carries the derived code"
        );

        let _ = delete_menu(
            admin(),
            Path("orders".into()),
            State(catalog.clone()),
            State(users.clone()),
            State(inv()),
            State(registry),
            State(scope()),
            State(audit()),
        )
        .await
        .unwrap();

        assert!(
            catalog
                .get_platform_role(system_role)
                .await
                .unwrap()
                .expect("the product still exists, so its role does")
                .menu_ids
                .is_empty(),
            "the derived ceiling no longer contains the deleted node"
        );
        assert!(
            users
                .find_by_id("p1")
                .await
                .unwrap()
                .unwrap()
                .permissions
                .is_empty(),
            "the derived role's holder lost the code with the node"
        );
    }

    fn users() -> SharedUsers {
        Arc::new(MemoryUserDirectory::new())
    }
    fn inv() -> SharedInvalidation {
        Arc::new(NoopSessionInvalidation)
    }

    /// `SessionInvalidation` double that counts revocations, so a test can tell
    /// "no holder was touched" from "a holder was re-materialized unchanged".
    #[derive(Default)]
    struct CountingInv {
        revokes: std::sync::atomic::AtomicUsize,
    }

    impl CountingInv {
        fn revokes(&self) -> usize {
            self.revokes.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    impl forge_kernel::core::SessionInvalidation for CountingInv {
        fn revoke_user_sessions<'a>(
            &'a self,
            _user_id: &'a str,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>>
        {
            Box::pin(async move {
                self.revokes
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Ok(())
            })
        }

        fn bump_perm_version<'a>(
            &'a self,
            _user_id: &'a str,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<u64, String>> + Send + 'a>>
        {
            Box::pin(async { Ok(0) })
        }
    }

    /// Menu node fixture shared with the role rule tests (`roles.rs`).
    pub(super) fn menu(id: &str, permission: Option<&str>) -> MenuRecord {
        MenuRecord {
            id: id.into(),
            title: id.into(),
            menu_type: "menu".into(),
            permission: permission.map(str::to_string),
            ..Default::default()
        }
    }

    async fn errors<T>(result: Result<T, WebError>) -> String {
        format!("{:?}", result.err().expect("expected an error"))
    }

    /// POST rejects a client-supplied id: role ids are server-owned (a client id
    /// could overwrite an existing role).
    #[tokio::test]
    async fn create_rejects_client_id() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let err = save_role(
            admin(),
            State(catalog),
            State(published()),
            State(products()),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                id: "client".into(),
                name: "x".into(),
                ..Default::default()
            }),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("client_id_forbidden"));
    }

    /// A custom scope travels with its department set and is stored as sent.
    #[tokio::test]
    async fn console_payload_carries_custom_departments() {
        let (catalog, products) = role_write_fixture().await;
        catalog
            .save_dept(DeptRecord {
                id: "d1".into(),
                parent_id: None,
                name: "HQ".into(),
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                sort: 0,
                status: "active".into(),
            })
            .await
            .unwrap();
        let payload = json!({
            "name": "ops",
            "remark": "custom scope",
            "status": "active",
            "sort": 0,
            "data_scope": "custom",
            "menu_ids": [],
            "dept_ids": ["d1"],
        });
        let role: RoleRecord =
            serde_json::from_value(payload).expect("console payload must deserialize");
        let out = save_role(
            admin(),
            State(catalog.clone()),
            State(published()),
            State(products),
            State(scope()),
            State(audit()),
            Json(role),
        )
        .await
        .unwrap();
        let id = out.0["data"]["id"].as_str().unwrap().to_string();
        let stored = catalog
            .get_role(forge_kernel::core::SINGLE_TENANT_ID.into(), id)
            .await
            .unwrap()
            .expect("stored");
        assert_eq!(stored.data_scope, DataScope::Custom);
        assert_eq!(stored.dept_ids, vec!["d1".to_string()]);
    }

    /// The exact JSON the role console sends (`RESOURCE_BEHAVIORS["system.roles"]
    /// .toBody`): no `id`, no `permissions`, and the v2 scope/status/sort fields.
    #[tokio::test]
    async fn console_payload_round_trips_scope_status_and_sort() {
        let (catalog, products) = role_write_fixture().await;
        catalog
            .save_menu(MenuRecord {
                id: "orders".into(),
                title: "Orders".into(),
                menu_type: "menu".into(),
                permission: Some("orders.access".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        let payload = json!({
            "name": "ops",
            "remark": null,
            "status": "disabled",
            "sort": 7,
            "data_scope": "dept",
            "menu_ids": ["orders"],
        });
        let role: RoleRecord =
            serde_json::from_value(payload).expect("console payload must deserialize");
        let out = save_role(
            admin(),
            State(catalog.clone()),
            State(published()),
            State(products),
            State(scope()),
            State(audit()),
            Json(role),
        )
        .await
        .unwrap();
        let id = out.0["data"]["id"].as_str().unwrap().to_string();
        let stored = catalog
            .get_role(forge_kernel::core::SINGLE_TENANT_ID.into(), id)
            .await
            .unwrap()
            .expect("stored");
        assert_eq!(stored.name, "ops");
        assert_eq!(stored.status, RoleStatus::Disabled);
        assert_eq!(stored.sort, 7);
        assert_eq!(stored.data_scope, DataScope::Dept);
        assert_eq!(stored.menu_ids, vec!["orders".to_string()]);
    }

    /// The department console payload (`DeptRecord` on the wire): `status` and
    /// `sort` are sent explicitly, so create/update must deserialize as-is.
    #[tokio::test]
    async fn dept_console_payload_round_trips_status() {
        let row: crate::catalog::DeptRecord = serde_json::from_value(json!({
            "parent_id": null,
            "name": "HQ",
            "sort": 2,
            "status": "disabled",
        }))
        .expect("dept console payload must deserialize");
        assert_eq!(row.name, "HQ");
        assert_eq!(row.sort, 2);
        assert_eq!(row.status, "disabled");
        assert!(row.id.is_empty());
        assert_eq!(row.tenant_id, None);
    }

    /// A created role gets a server id and derives everything from menu nodes.
    #[tokio::test]
    async fn create_derives_permissions_from_nodes() {
        let (catalog, products) = role_write_fixture().await;
        catalog
            .save_menu(MenuRecord {
                id: "orders.create".into(),
                title: "Create".into(),
                menu_type: "button".into(),
                parent_id: Some("orders".into()),
                permission: Some("orders.create".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        let out = save_role(
            admin(),
            State(catalog),
            State(published()),
            State(products),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                name: "ops".into(),
                menu_ids: vec!["orders.create".into()],
                data_scope: DataScope::SelfOnly,
                ..Default::default()
            }),
        )
        .await
        .unwrap();
        let body = out.0;
        assert!(body["data"]["id"].as_str().unwrap().len() > 10);
        assert_eq!(body["data"]["menu_ids"], json!(["orders.create"]));
    }

    /// `system` marks a role **derived** from a product (the clamp rewrites it,
    /// product delete removes it), so a client may not claim it: a create that
    /// sends `system: true` stores a plain user-authored role. `product_id` is
    /// server-owned as well — the session product wins, the payload is dropped.
    #[tokio::test]
    async fn post_forces_non_system_and_drops_the_client_product() {
        let (catalog, products) = role_write_fixture().await;
        let out = save_role(
            admin(),
            State(catalog.clone()),
            State(published()),
            State(products),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                name: "ops".into(),
                system: true,
                product_id: Some("ghost.product".into()),
                ..Default::default()
            }),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["system"], json!(false));
        assert_eq!(out.0["data"]["product_id"], json!(SESSION_PRODUCT));
        let id = out.0["data"]["id"].as_str().unwrap().to_string();
        let stored = catalog
            .get_role(forge_kernel::core::SINGLE_TENANT_ID.into(), id)
            .await
            .unwrap()
            .expect("stored");
        assert!(!stored.system);
        assert_eq!(
            stored.product_id.as_deref(),
            Some(SESSION_PRODUCT),
            "the session product stamps the row; the client value is never persisted"
        );
    }

    /// Same rule on the deployment domain: the payload flag is dropped there too,
    /// and the product is the payload's (a deployment create names it).
    #[tokio::test]
    async fn platform_post_forces_non_system() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let mut platform_admin = actor("admin", &["*"], None);
        platform_admin.tenant = forge_auth::TenantBinding::Global;
        platform_admin.user.is_super_admin = true;
        let out = save_role(
            platform_admin,
            State(catalog.clone()),
            State(published()),
            State(products()),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                id: String::new(),
                tenant_id: None,
                name: "平台运营".into(),
                system: true,
                product_id: Some(SESSION_PRODUCT.into()),
                ..Default::default()
            }),
        )
        .await
        .unwrap();
        let id = out.0["data"]["id"].as_str().unwrap().to_string();
        let stored = catalog
            .get_platform_role(id)
            .await
            .unwrap()
            .expect("stored");
        assert!(!stored.system);
        assert_eq!(stored.product_id.as_deref(), Some(SESSION_PRODUCT));
    }

    /// On update both columns come from the stored row: a payload cannot turn an
    /// operator role into a derived one, nor detach a clamped business role from
    /// the product that bounds it.
    #[tokio::test]
    async fn put_keeps_the_server_owned_system_flag_and_product() {
        let (catalog, products) = role_write_fixture().await;
        catalog
            .save_role(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                id: "r1".into(),
                name: "ops".into(),
                product_id: Some(SESSION_PRODUCT.into()),
                ..Default::default()
            })
            .await
            .unwrap();
        let _ = save_role_put(
            admin(),
            Path("r1".into()),
            State(catalog.clone()),
            State(users()),
            State(inv()),
            State(published()),
            State(products),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                name: "ops".into(),
                system: true,
                product_id: Some("other.product".into()),
                ..Default::default()
            }),
        )
        .await
        .unwrap();
        let stored = catalog
            .get_role(forge_kernel::core::SINGLE_TENANT_ID.into(), "r1".into())
            .await
            .unwrap()
            .unwrap();
        assert!(!stored.system, "the payload must not mint a derived role");
        assert_eq!(stored.product_id.as_deref(), Some(SESSION_PRODUCT));
    }

    /// Tenant domain: a role always lives in a product, so a session without one
    /// cannot write one.
    #[tokio::test]
    async fn tenant_create_requires_a_session_product() {
        let (catalog, products) = role_write_fixture().await;
        let err = save_role(
            actor("ops", &["*"], Some("all")),
            State(catalog),
            State(published()),
            State(products),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                name: "ops".into(),
                ..Default::default()
            }),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, WebError::Forbidden(ref code) if code == "product_required"),
            "{err:?}"
        );
    }

    /// Tenant domain: the session product must be assigned to the tenant — a
    /// role can never be written into a product context its tenant lacks, and a
    /// payload naming an **assigned** product cannot redirect the write: the
    /// session is the only source.
    #[tokio::test]
    async fn tenant_create_cannot_widen_via_the_payload_product() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        // The tenant does hold another product; the session still names
        // `commerce.suite`, which the tenant does not hold.
        assign_products(
            &catalog,
            forge_kernel::core::SINGLE_TENANT_ID,
            &["content.suite"],
        )
        .await;
        let err = save_role(
            admin(),
            State(catalog),
            State(published()),
            State(products()),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                name: "ops".into(),
                product_id: Some("content.suite".into()),
                ..Default::default()
            }),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, WebError::Forbidden(ref code) if code == "product_not_assigned"),
            "{err:?}"
        );
    }

    /// Tenant domain: grants stay inside the tenant ceiling of the product.
    #[tokio::test]
    async fn tenant_create_rejects_menus_outside_the_product() {
        let (catalog, products) = role_write_fixture().await;
        // A real node — of another product, so the grant itself is legal.
        catalog.save_menu(menu("cms.page", None)).await.unwrap();
        let err = save_role(
            admin(),
            State(catalog),
            State(published()),
            State(products),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                name: "ops".into(),
                menu_ids: vec!["cms.page".into()],
                ..Default::default()
            }),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, WebError::BadRequest(ref code) if code == "role_menu_out_of_product"),
            "{err:?}"
        );
    }

    /// Tenant domain, create: an ancestor directory of a scoped leaf is part of
    /// the ceiling (`Product::expanded_menu_ids`), so granting the directory of
    /// an allowed leaf is legal even though the scope names only the leaf.
    #[tokio::test]
    async fn tenant_create_accepts_an_ancestor_directory_of_a_scoped_leaf() {
        let (catalog, products) = role_write_fixture().await;
        // The tenant holds `content.suite`, whose explicit scope names only the
        // leaf `cms.page`.
        assign_products(
            &catalog,
            forge_kernel::core::SINGLE_TENANT_ID,
            &[SESSION_PRODUCT, "content.suite"],
        )
        .await;
        catalog
            .save_menu(MenuRecord {
                id: "cms".into(),
                title: "Cms".into(),
                menu_type: "dir".into(),
                ..Default::default()
            })
            .await
            .unwrap();
        catalog
            .save_menu(MenuRecord {
                id: "cms.page".into(),
                parent_id: Some("cms".into()),
                title: "Pages".into(),
                menu_type: "menu".into(),
                ..Default::default()
            })
            .await
            .unwrap();
        let mut actor = tenant_operator("u1", &["*"], Some("t1"));
        actor.product_id = Some("content.suite".into());
        let out = save_role(
            actor,
            State(catalog.clone()),
            State(published()),
            State(products),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                name: "cms 运营".into(),
                menu_ids: vec!["cms".into()],
                ..Default::default()
            }),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["product_id"], json!("content.suite"));
        let id = out.0["data"]["id"].as_str().unwrap().to_string();
        let stored = catalog
            .get_role(forge_kernel::core::SINGLE_TENANT_ID.into(), id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.menu_ids, vec!["cms".to_string()]);
    }

    /// Tenant domain, create: the session product stamps the row.
    #[tokio::test]
    async fn tenant_create_stamps_the_session_product() {
        let (catalog, products) = role_write_fixture().await;
        let out = save_role(
            admin(),
            State(catalog.clone()),
            State(published()),
            State(products),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                name: "ops".into(),
                ..Default::default()
            }),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["product_id"], json!(SESSION_PRODUCT));
        let id = out.0["data"]["id"].as_str().unwrap().to_string();
        let stored = catalog
            .get_role(forge_kernel::core::SINGLE_TENANT_ID.into(), id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.product_id.as_deref(), Some(SESSION_PRODUCT));
    }

    /// Deployment domain: the payload must name a catalog product.
    #[tokio::test]
    async fn platform_create_requires_a_catalog_product() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let missing = save_role(
            platform_admin(),
            State(catalog.clone()),
            State(published()),
            State(products()),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                name: "平台运营".into(),
                ..Default::default()
            }),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(missing, WebError::BadRequest(ref code) if code == "product_required"),
            "{missing:?}"
        );
        let unknown = save_role(
            platform_admin(),
            State(catalog),
            State(published()),
            State(products()),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                name: "平台运营".into(),
                product_id: Some("ghost.product".into()),
                ..Default::default()
            }),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(unknown, WebError::BadRequest(ref code) if code == "product_unknown"),
            "{unknown:?}"
        );
    }

    /// Deployment domain: a valid product still bounds the grants (the full
    /// product ceiling, before any tenant narrowing).
    #[tokio::test]
    async fn platform_create_rejects_menus_outside_the_product() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog.save_menu(menu("cms.page", None)).await.unwrap();
        let err = save_role(
            platform_admin(),
            State(catalog),
            State(published()),
            State(products()),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                name: "平台运营".into(),
                product_id: Some(SESSION_PRODUCT.into()),
                menu_ids: vec!["cms.page".into()],
                ..Default::default()
            }),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, WebError::BadRequest(ref code) if code == "role_menu_out_of_product"),
            "{err:?}"
        );
    }

    /// Edit: `product_id` is the row's provenance. The payload value is ignored
    /// and the menus are revalidated against the **stored** product's ceiling.
    #[tokio::test]
    async fn put_ignores_the_payload_product_and_revalidates_the_stored_ceiling() {
        let (catalog, products) = role_write_fixture().await;
        catalog
            .save_menu(menu("orders", Some("orders.access")))
            .await
            .unwrap();
        catalog.save_menu(menu("cms.page", None)).await.unwrap();
        catalog
            .save_role(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                id: "r1".into(),
                name: "ops".into(),
                product_id: Some(SESSION_PRODUCT.into()),
                menu_ids: vec!["orders".into()],
                ..Default::default()
            })
            .await
            .unwrap();
        let err = save_role_put(
            admin(),
            Path("r1".into()),
            State(catalog.clone()),
            State(users()),
            State(inv()),
            State(published()),
            State(products.clone()),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                name: "ops".into(),
                product_id: Some("content.suite".into()),
                menu_ids: vec!["cms.page".into()],
                ..Default::default()
            }),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, WebError::BadRequest(ref code) if code == "role_menu_out_of_product"),
            "an edit may not import the ceiling of the payload product: {err:?}"
        );

        let out = save_role_put(
            admin(),
            Path("r1".into()),
            State(catalog.clone()),
            State(users()),
            State(inv()),
            State(published()),
            State(products),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                name: "ops-renamed".into(),
                product_id: Some("content.suite".into()),
                menu_ids: vec!["orders".into()],
                ..Default::default()
            }),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["product_id"], json!(SESSION_PRODUCT));
        assert_eq!(
            catalog
                .get_role(forge_kernel::core::SINGLE_TENANT_ID.into(), "r1".into())
                .await
                .unwrap()
                .unwrap()
                .product_id
                .as_deref(),
            Some(SESSION_PRODUCT)
        );
    }

    /// Edit: a role bound to another product belongs to another product context,
    /// which this session cannot edit.
    #[tokio::test]
    async fn put_rejects_a_role_of_another_product() {
        let (catalog, products) = role_write_fixture().await;
        catalog
            .save_role(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                id: "r1".into(),
                name: "cms-ops".into(),
                product_id: Some("content.suite".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        let err = save_role_put(
            admin(),
            Path("r1".into()),
            State(catalog),
            State(users()),
            State(inv()),
            State(published()),
            State(products),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                name: "hijacked".into(),
                ..Default::default()
            }),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, WebError::Forbidden(ref code) if code == "product_not_assigned"),
            "{err:?}"
        );
    }

    /// Deployment edit: the stored product wins over the payload there too.
    #[tokio::test]
    async fn platform_put_keeps_the_stored_product() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog
            .save_menu(menu("orders", Some("orders.access")))
            .await
            .unwrap();
        catalog.save_menu(menu("cms.page", None)).await.unwrap();
        catalog
            .save_role(RoleRecord {
                id: "platform-r1".into(),
                scope: RoleScope::Deployment,
                tenant_id: None,
                name: "平台运营".into(),
                product_id: Some(SESSION_PRODUCT.into()),
                menu_ids: vec!["orders".into()],
                ..Default::default()
            })
            .await
            .unwrap();
        let err = save_role_put(
            platform_admin(),
            Path("platform-r1".into()),
            State(catalog.clone()),
            State(users()),
            State(inv()),
            State(published()),
            State(products()),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                name: "平台运营".into(),
                product_id: Some("content.suite".into()),
                menu_ids: vec!["cms.page".into()],
                ..Default::default()
            }),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, WebError::BadRequest(ref code) if code == "role_menu_out_of_product"),
            "{err:?}"
        );

        let out = save_role_put(
            platform_admin(),
            Path("platform-r1".into()),
            State(catalog.clone()),
            State(users()),
            State(inv()),
            State(published()),
            State(products()),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                name: "平台运营".into(),
                product_id: Some("content.suite".into()),
                menu_ids: vec!["orders".into()],
                ..Default::default()
            }),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["product_id"], json!(SESSION_PRODUCT));
    }

    /// A derived role is read-only: it is rewritten from the product definition on
    /// every product save, so an edit would be silently lost (and, until then,
    /// its holders would carry menus outside the product ceiling).
    #[tokio::test]
    async fn put_rejects_immutable_system_role() {
        let (catalog, products) = role_write_fixture().await;
        catalog
            .save_role(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                id: "t1:sys:commerce.suite".into(),
                name: "商城管理员".into(),
                product_id: Some(SESSION_PRODUCT.into()),
                system: true,
                ..Default::default()
            })
            .await
            .unwrap();
        let err = save_role_put(
            admin(),
            Path("t1:sys:commerce.suite".into()),
            State(catalog.clone()),
            State(users()),
            State(inv()),
            State(published()),
            State(products),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                name: "hijacked".into(),
                ..Default::default()
            }),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, WebError::Forbidden(ref code) if code == "system_role_immutable"),
            "{err:?}"
        );
        assert_eq!(
            catalog
                .get_role(
                    forge_kernel::core::SINGLE_TENANT_ID.into(),
                    "t1:sys:commerce.suite".into()
                )
                .await
                .unwrap()
                .unwrap()
                .name,
            "商城管理员"
        );
    }

    /// Same read-only rule on the deployment domain: the product's platform-level
    /// system role is rewritten by the product sync, so a PUT is a 403 too.
    #[tokio::test]
    async fn platform_put_rejects_immutable_system_role() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog
            .save_role(RoleRecord {
                id: crate::role_product::deployment_system_role_id("commerce.suite"),
                scope: RoleScope::Deployment,
                tenant_id: None,
                name: "商城管理员".into(),
                product_id: Some("commerce.suite".into()),
                system: true,
                ..Default::default()
            })
            .await
            .unwrap();
        let id = crate::role_product::deployment_system_role_id("commerce.suite");
        let err = save_role_put(
            platform_admin(),
            Path(id.clone()),
            State(catalog.clone()),
            State(users()),
            State(inv()),
            State(published()),
            State(products()),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                name: "hijacked".into(),
                ..Default::default()
            }),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, WebError::Forbidden(ref code) if code == "system_role_immutable"),
            "{err:?}"
        );
        assert_eq!(
            catalog.get_platform_role(id).await.unwrap().unwrap().name,
            "商城管理员"
        );
    }

    /// DELETE of a derived role is refused as well: the product sync would
    /// recreate it, so a console delete cannot be a durable state.
    #[tokio::test]
    async fn delete_rejects_immutable_system_role() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog
            .save_role(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                id: "t1:sys:commerce.suite".into(),
                name: "商城管理员".into(),
                product_id: Some("commerce.suite".into()),
                system: true,
                ..Default::default()
            })
            .await
            .unwrap();
        let err = delete_role(
            admin(),
            Path("t1:sys:commerce.suite".into()),
            State(catalog.clone()),
            State(users()),
            State(inv()),
            State(scope()),
            State(audit()),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, WebError::Forbidden(ref code) if code == "system_role_immutable"),
            "{err:?}"
        );
        assert!(catalog
            .get_role(
                forge_kernel::core::SINGLE_TENANT_ID.into(),
                "t1:sys:commerce.suite".into()
            )
            .await
            .unwrap()
            .is_some());
    }

    /// The deployment domain shares the same delete guard.
    #[tokio::test]
    async fn platform_delete_rejects_immutable_system_role() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let id = crate::role_product::deployment_system_role_id("commerce.suite");
        catalog
            .save_role(RoleRecord {
                id: id.clone(),
                scope: RoleScope::Deployment,
                tenant_id: None,
                name: "商城管理员".into(),
                product_id: Some("commerce.suite".into()),
                system: true,
                ..Default::default()
            })
            .await
            .unwrap();
        let err = delete_role(
            platform_admin(),
            Path(id.clone()),
            State(catalog.clone()),
            State(users()),
            State(inv()),
            State(scope()),
            State(audit()),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, WebError::Forbidden(ref code) if code == "system_role_immutable"),
            "{err:?}"
        );
        assert!(catalog.get_platform_role(id).await.unwrap().is_some());
    }

    #[tokio::test]
    async fn create_rejects_scope_escalation() {
        let (catalog, products) = role_write_fixture().await;
        let err = errors(
            save_role(
                tenant_operator("ops", &["system.role.update"], Some("dept")),
                State(catalog),
                State(published()),
                State(products),
                State(scope()),
                State(audit()),
                Json(RoleRecord {
                    tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                    name: "all-seeing".into(),
                    data_scope: DataScope::All,
                    ..Default::default()
                }),
            )
            .await,
        )
        .await;
        assert!(err.contains("scope_escalation"), "{err}");
    }

    #[tokio::test]
    async fn create_rejects_custom_scope_without_depts() {
        let (catalog, products) = role_write_fixture().await;
        let err = errors(
            save_role(
                admin(),
                State(catalog),
                State(published()),
                State(products),
                State(scope()),
                State(audit()),
                Json(RoleRecord {
                    tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                    name: "custom".into(),
                    data_scope: DataScope::Custom,
                    ..Default::default()
                }),
            )
            .await,
        )
        .await;
        assert!(err.contains("role.scope_depts.required"), "{err}");
    }

    #[tokio::test]
    async fn create_rejects_unknown_depts() {
        let (catalog, products) = role_write_fixture().await;
        let err = errors(
            save_role(
                admin(),
                State(catalog),
                State(published()),
                State(products),
                State(scope()),
                State(audit()),
                Json(RoleRecord {
                    tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                    name: "custom".into(),
                    data_scope: DataScope::Custom,
                    dept_ids: vec!["ghost".into()],
                    ..Default::default()
                }),
            )
            .await,
        )
        .await;
        assert!(err.contains("role.scope_depts.unknown"), "{err}");
    }

    /// PUT of an unknown id is a 404, never an implicit create.
    #[tokio::test]
    async fn put_unknown_role_is_not_found() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let err = errors(
            save_role_put(
                admin(),
                Path("ghost".into()),
                State(catalog),
                State(users()),
                State(inv()),
                State(published()),
                State(products()),
                State(scope()),
                State(audit()),
                Json(RoleRecord {
                    tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                    name: "ghost".into(),
                    ..Default::default()
                }),
            )
            .await,
        )
        .await;
        assert!(err.contains("NotFound"), "{err}");
    }

    /// Authorization runs before the existence lookup: a caller who may not
    /// write roles learns nothing about which ids exist.
    #[tokio::test]
    async fn put_checks_permission_before_lookup() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let err = errors(
            save_role_put(
                actor("reader", &["audit.read"], None),
                Path("ghost".into()),
                State(catalog),
                State(users()),
                State(inv()),
                State(published()),
                State(products()),
                State(scope()),
                State(audit()),
                Json(RoleRecord {
                    tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                    name: "ghost".into(),
                    ..Default::default()
                }),
            )
            .await,
        )
        .await;
        assert!(err.contains("missing permission"), "{err}");
    }

    /// `created_at` is server-owned on update too: the body may try to grant it
    /// but the stored value wins.
    #[tokio::test]
    async fn put_preserves_created_at() {
        let (catalog, products) = role_write_fixture().await;
        catalog
            .save_role(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                id: "r1".into(),
                name: "ops".into(),
                product_id: Some(SESSION_PRODUCT.into()),
                created_at: 111,
                updated_at: 111,
                ..Default::default()
            })
            .await
            .unwrap();
        let out = save_role_put(
            admin(),
            Path("r1".into()),
            State(catalog.clone()),
            State(users()),
            State(inv()),
            State(published()),
            State(products),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                id: "other".into(),
                name: "ops-renamed".into(),
                created_at: 999,
                updated_at: 999,
                menu_ids: vec![],
                ..Default::default()
            }),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["id"], "r1");
        let stored = catalog
            .get_role(forge_kernel::core::SINGLE_TENANT_ID.into(), "r1".into())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.created_at, 111);
        assert_eq!(stored.name, "ops-renamed");
        assert!(stored.updated_at > 111);
        assert!(catalog
            .get_role(forge_kernel::core::SINGLE_TENANT_ID.into(), "other".into())
            .await
            .unwrap()
            .is_none());
    }

    /// Deleting a role strips it from holders, re-materializes their
    /// authorization (empty) and never leaves a dangling assignment.
    #[tokio::test]
    async fn delete_role_strips_holder_assignment() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        catalog
            .save_menu(menu("orders", Some("orders.access")))
            .await
            .unwrap();
        catalog
            .save_role(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                id: "r1".into(),
                name: "ops".into(),
                menu_ids: vec!["orders".into()],
                ..Default::default()
            })
            .await
            .unwrap();
        users.save(account("u1", &["orders.access"])).await.unwrap();
        catalog
            .save_membership(crate::catalog::active_membership(
                "u1",
                forge_kernel::core::SINGLE_TENANT_ID,
                vec!["r1".into()],
                None,
            ))
            .await
            .unwrap();

        let _ = delete_role(
            admin(),
            Path("r1".into()),
            State(catalog.clone()),
            State(users.clone()),
            State(inv()),
            State(scope()),
            State(audit()),
        )
        .await
        .unwrap();

        assert!(catalog
            .get_role(forge_kernel::core::SINGLE_TENANT_ID.into(), "r1".into())
            .await
            .unwrap()
            .is_none());
        assert!(catalog
            .get_membership("u1".into(), forge_kernel::core::SINGLE_TENANT_ID.into())
            .await
            .unwrap()
            .expect("membership")
            .role_ids
            .is_empty());
        let saved = users.find_by_id("u1").await.unwrap().unwrap();
        assert!(saved.permissions.is_empty());
        assert_eq!(saved.perm_version, 2);
    }

    /// DELETE of an unknown id is a 404 (no silent success).
    #[tokio::test]
    async fn delete_unknown_role_is_not_found() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let err = errors(
            delete_role(
                admin(),
                Path("ghost".into()),
                State(catalog),
                State(users()),
                State(inv()),
                State(scope()),
                State(audit()),
            )
            .await,
        )
        .await;
        assert!(err.contains("NotFound"), "{err}");
    }

    /// A PUT that changes anything feeding materialized authorization
    /// (`menu_ids` / `status` / `data_scope` / `dept_ids`) reaches the holder:
    /// permissions, scope attrs and `perm_version` all move.
    #[tokio::test]
    async fn put_resyncs_holder_authorization() {
        let (catalog, products) = role_write_fixture().await;
        let users = users();
        let inv = Arc::new(CountingInv::default());
        catalog
            .save_menu(menu("orders", Some("orders.access")))
            .await
            .unwrap();
        catalog
            .save_menu(menu("orders.create", Some("orders.create")))
            .await
            .unwrap();
        catalog
            .save_role(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                id: "r1".into(),
                name: "ops".into(),
                product_id: Some(SESSION_PRODUCT.into()),
                menu_ids: vec!["orders".into()],
                ..Default::default()
            })
            .await
            .unwrap();
        users.save(account("u1", &["orders.access"])).await.unwrap();
        catalog
            .save_membership(crate::catalog::active_membership(
                "u1",
                forge_kernel::core::SINGLE_TENANT_ID,
                vec!["r1".into()],
                None,
            ))
            .await
            .unwrap();

        let _ = save_role_put(
            admin(),
            Path("r1".into()),
            State(catalog.clone()),
            State(users.clone()),
            State(inv.clone() as SharedInvalidation),
            State(published()),
            State(products),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                name: "ops".into(),
                menu_ids: vec!["orders".into(), "orders.create".into()],
                data_scope: DataScope::Dept,
                ..Default::default()
            }),
        )
        .await
        .unwrap();

        let saved = users.find_by_id("u1").await.unwrap().unwrap();
        assert_eq!(
            saved.permissions,
            vec!["orders.access".to_string(), "orders.create".to_string()]
        );
        assert_eq!(saved.attrs.get(crate::SCOPE_ATTR), Some("dept"));
        assert_eq!(saved.perm_version, 2);
        assert_eq!(inv.revokes(), 1);
    }

    /// A cosmetic PUT (name / remark / sort) changes no authorization input, so
    /// the holder keeps its session: no `perm_version` bump, no revocation.
    #[tokio::test]
    async fn put_cosmetic_edit_does_not_touch_holders() {
        let (catalog, products) = role_write_fixture().await;
        let users = users();
        let inv = Arc::new(CountingInv::default());
        catalog
            .save_menu(menu("orders", Some("orders.access")))
            .await
            .unwrap();
        catalog
            .save_role(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                id: "r1".into(),
                name: "ops".into(),
                product_id: Some(SESSION_PRODUCT.into()),
                menu_ids: vec!["orders".into()],
                ..Default::default()
            })
            .await
            .unwrap();
        let mut holder = account("u1", &["orders.access"]);
        holder.attrs.insert(crate::SCOPE_ATTR, "self");
        users.save(holder).await.unwrap();
        catalog
            .save_membership(crate::catalog::active_membership(
                "u1",
                forge_kernel::core::SINGLE_TENANT_ID,
                vec!["r1".into()],
                None,
            ))
            .await
            .unwrap();

        let _ = save_role_put(
            admin(),
            Path("r1".into()),
            State(catalog.clone()),
            State(users.clone()),
            State(inv.clone() as SharedInvalidation),
            State(published()),
            State(products),
            State(scope()),
            State(audit()),
            Json(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                name: "ops-renamed".into(),
                remark: Some("cosmetic".into()),
                sort: 7,
                menu_ids: vec!["orders".into()],
                ..Default::default()
            }),
        )
        .await
        .unwrap();

        let saved = users.find_by_id("u1").await.unwrap().unwrap();
        assert_eq!(saved.permissions, vec!["orders.access".to_string()]);
        assert_eq!(saved.attrs.get(crate::SCOPE_ATTR), Some("self"));
        assert_eq!(saved.perm_version, 1);
        assert_eq!(inv.revokes(), 0);
        assert_eq!(
            catalog
                .get_role(forge_kernel::core::SINGLE_TENANT_ID.into(), "r1".into())
                .await
                .unwrap()
                .unwrap()
                .name,
            "ops-renamed"
        );
    }

    /// Role lists page in a stable `(sort, created_at, id)` order.
    #[tokio::test]
    async fn list_roles_pages_in_stable_order() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        for (id, sort) in [("b", 2), ("c", 1), ("a", 1)] {
            catalog
                .save_role(RoleRecord {
                    tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                    id: id.into(),
                    name: id.into(),
                    sort,
                    ..Default::default()
                })
                .await
                .unwrap();
        }
        let out = list_roles(
            admin(),
            State(catalog),
            State(scope()),
            Query(BTreeMap::<String, String>::new()),
        )
        .await
        .unwrap();
        let ids: Vec<String> = out.0["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["id"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(ids, vec!["a", "c", "b"]);
    }

    /// Disabled roles contribute nothing to the navigation tree.
    #[tokio::test]
    async fn menus_tree_counts_only_active_roles() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog.save_menu(platform_menu("dashboard")).await.unwrap();
        catalog
            .save_role(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                id: "r1".into(),
                name: "ops".into(),
                menu_ids: vec!["dashboard".into()],
                status: RoleStatus::Disabled,
                ..Default::default()
            })
            .await
            .unwrap();
        catalog
            .save_membership(crate::catalog::active_membership(
                "u1",
                forge_kernel::core::SINGLE_TENANT_ID,
                vec!["r1".into()],
                None,
            ))
            .await
            .unwrap();
        let apps = platform_app_catalog();
        let products = platform_product_registry(apps.as_ref());
        let out = menus_tree(
            platform_product_actor("u1", &[]),
            State(catalog),
            State(scope()),
            State(apps),
            State(empty_shell_resolver()),
            State(products),
            Query(BTreeMap::new()),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"].as_array().unwrap().len(), 0);
    }

    /// Wildcard navigation is the `is_super_admin` flag only: an ordinary
    /// account holding a role sees exactly the nodes that role lists, and a
    /// grant-less role widens nothing.
    #[tokio::test]
    async fn menus_tree_wildcard_requires_the_super_admin_flag() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog.save_menu(platform_menu("dashboard")).await.unwrap();
        catalog
            .save_role(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                id: "role-admin".into(),
                name: "Administrator".into(),
                ..Default::default()
            })
            .await
            .unwrap();

        let apps = platform_app_catalog();
        let products = platform_product_registry(apps.as_ref());
        let ungranted = menus_tree(
            platform_product_actor("u1", &[]),
            State(catalog.clone()),
            State(scope()),
            State(apps.clone()),
            State(empty_shell_resolver()),
            State(products.clone()),
            Query(BTreeMap::new()),
        )
        .await
        .unwrap();
        assert_eq!(ungranted.0["data"].as_array().unwrap().len(), 0);

        // A held grant-less role is still no wildcard.
        catalog
            .save_membership(crate::catalog::active_membership(
                "u1",
                forge_kernel::core::SINGLE_TENANT_ID,
                vec!["role-admin".into()],
                None,
            ))
            .await
            .unwrap();
        let holder = menus_tree(
            platform_product_actor("u1", &[]),
            State(catalog.clone()),
            State(scope()),
            State(apps.clone()),
            State(empty_shell_resolver()),
            State(products.clone()),
            Query(BTreeMap::new()),
        )
        .await
        .unwrap();
        assert_eq!(holder.0["data"].as_array().unwrap().len(), 0);

        // The flag widens the tree without any role.
        let mut flagged = platform_product_actor("u1", &[]);
        flagged.user.is_super_admin = true;
        let root = menus_tree(
            flagged,
            State(catalog),
            State(scope()),
            State(apps),
            State(empty_shell_resolver()),
            State(products),
            Query(BTreeMap::new()),
        )
        .await
        .unwrap();
        let rows = root.0["data"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], "dashboard");
    }

    /// An unbound session cannot read a navigation tree (v7: the session scope
    /// is the product, not an application).
    #[tokio::test]
    async fn menus_tree_requires_a_bound_product() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog.save_menu(platform_menu("dashboard")).await.unwrap();
        let apps = platform_app_catalog();
        let products = platform_product_registry(apps.as_ref());
        let err = menus_tree(
            actor("u1", &[], None),
            State(catalog),
            State(scope()),
            State(apps),
            State(empty_shell_resolver()),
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

    #[tokio::test]
    async fn menus_tree_platform_console_is_product_scoped() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog
            .save_menu(MenuRecord {
                id: "dashboard".into(),
                title: "Dashboard".into(),
                menu_type: "menu".into(),
                owner_id: Some(crate::MODULE_ID.into()),
                ..Default::default()
            })
            .await
            .unwrap();
        catalog
            .save_menu(MenuRecord {
                id: "biz.mall".into(),
                title: "Mall".into(),
                menu_type: "menu".into(),
                path: Some("/biz/mall".into()),
                component_key: Some("mall".into()),
                owner_id: Some("forge.module.mall".into()),
                ..Default::default()
            })
            .await
            .unwrap();

        let descriptors = vec![
            forge_kernel::module::ModuleDescriptor::new(crate::MODULE_ID)
                .module_kind(forge_kernel::module::ModuleKind::Platform),
            forge_kernel::module::ModuleDescriptor::new("forge.module.mall")
                .module_kind(forge_kernel::module::ModuleKind::App),
        ];
        let surfaces = vec![
            (
                crate::MODULE_ID.into(),
                crate::platform_application_surface(),
            ),
            (
                "forge.module.mall".into(),
                forge_admin_runtime::ApplicationSurface {
                    title: "Mall".into(),
                    title_i18n: Default::default(),
                    icon: None,
                    sort: 10,
                    home_path: "/biz/mall".into(),
                includes: forge_admin_runtime::ShellIncludes::default(),
                },
            ),
        ];
        let app_catalog = Arc::new(
            crate::app_catalog::AppCatalog::build(&descriptors, &surfaces).expect("catalog"),
        );

        let products = platform_product_registry(app_catalog.as_ref());
        let mut admin_actor = platform_product_actor("admin", &["*"]);
        admin_actor.user.is_super_admin = true;

        let out = menus_tree(
            admin_actor,
            State(catalog),
            State(scope()),
            State(app_catalog),
            State(empty_shell_resolver()),
            State(products),
            Query(BTreeMap::new()),
        )
        .await
        .unwrap();
        let ids: BTreeSet<&str> = out.0["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n["id"].as_str().unwrap())
            .collect();
        assert!(ids.contains("dashboard"), "{ids:?}");
        assert!(
            !ids.contains("biz.mall"),
            "super admin no longer merges every application: {ids:?}"
        );
    }

    #[tokio::test]
    async fn menus_tree_projects_shell_packs_for_bound_app() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        for (id, parent, owner, permission) in [
            ("biz.mall", None, "forge.module.mall", Some("mall.access")),
            ("system", None, crate::MODULE_ID, None),
            (
                "system.users",
                Some("system"),
                crate::MODULE_ID,
                Some("system.user.access"),
            ),
        ] {
            catalog
                .save_menu(MenuRecord {
                    id: id.into(),
                    parent_id: parent.map(str::to_string),
                    title: id.into(),
                    menu_type: if parent.is_none() && id == "system" {
                        "dir".into()
                    } else {
                        "menu".into()
                    },
                    permission: permission.map(str::to_string),
                    owner_id: Some(owner.into()),
                    ..Default::default()
                })
                .await
                .unwrap();
        }
        let descriptors = vec![
            forge_kernel::module::ModuleDescriptor::new(crate::MODULE_ID)
                .module_kind(forge_kernel::module::ModuleKind::Platform),
            forge_kernel::module::ModuleDescriptor::new("forge.module.mall")
                .module_kind(forge_kernel::module::ModuleKind::App),
        ];
        let surfaces = vec![
            (
                crate::MODULE_ID.into(),
                crate::platform_application_surface(),
            ),
            (
                "forge.module.mall".into(),
                forge_admin_runtime::ApplicationSurface {
                    title: "Mall".into(),
                    title_i18n: Default::default(),
                    icon: None,
                    sort: 10,
                    home_path: "/biz/mall".into(),
                    includes: forge_admin_runtime::ShellIncludes {
                        required: &["identity.staff"],
                        optional: &[],
                    },
                },
            ),
        ];
        let app_catalog = Arc::new(
            crate::app_catalog::AppCatalog::build(&descriptors, &surfaces).expect("catalog"),
        );
        let packs = vec![forge_admin_runtime::ShellPack {
            id: "identity.staff".into(),
            title: "组织与权限".into(),
            title_i18n: Default::default(),
            provider_id: crate::MODULE_ID.into(),
            menu_ids: vec!["system.users".into()],
            route_prefixes: vec!["/admin/users".into()],
            sort: 10,
        }];
        let scopes = vec![
            forge_admin_runtime::AdminRouteScope {
                owner_id: crate::MODULE_ID.into(),
                prefixes: vec!["/admin/users".into()],
            },
            forge_admin_runtime::AdminRouteScope {
                owner_id: "forge.module.mall".into(),
                prefixes: vec!["/admin/mall".into()],
            },
        ];
        let seeds = vec![
            forge_admin_runtime::MenuSeed {
                id: "system.users".into(),
                owner_id: crate::MODULE_ID.into(),
                ..Default::default()
            },
            forge_admin_runtime::MenuSeed {
                id: "biz.mall".into(),
                owner_id: "forge.module.mall".into(),
                ..Default::default()
            },
        ];
        let shell_index = Arc::new(
            crate::AppShellIndex::build(
                app_catalog.as_ref(),
                &descriptors,
                &surfaces,
                &packs,
                &scopes,
                &seeds,
            )
            .expect("shell index"),
        );
        let shell_resolver = Arc::new(crate::ShellResolver::new(
            shell_index,
            Arc::new(crate::product_catalog::ProductRegistry::from_catalog(crate::product_catalog::ProductCatalog::default())),
            catalog.clone(),
            crate::tenant::TenantScope::Single,
            std::time::Duration::from_secs(60),
        ));

        let products = Arc::new(ProductRegistry::from_catalog(
            ProductCatalog::build(
                vec![Product {
                    id: "commerce.suite".into(),
                    title: "Commerce".into(),
                    apps: vec!["forge.app.mall".into()],
                    ..Default::default()
                }],
                app_catalog.as_ref(),
            )
            .expect("products"),
        ));
        let mut mall_actor = actor("u1", &["*"], None);
        // The shell projection is the subject here; navigation authority is the
        // super-admin flag (no role row carries the wildcard).
        mall_actor.user.is_super_admin = true;
        mall_actor.product_id = Some("commerce.suite".into());
        let out = menus_tree(
            mall_actor,
            State(catalog),
            State(scope()),
            State(app_catalog),
            State(shell_resolver),
            State(products),
            Query(BTreeMap::new()),
        )
        .await
        .unwrap();
        let roots = out.0["data"].as_array().unwrap();
        let embed = roots
            .iter()
            .find(|n| n["id"] == "shell.embed.identity.staff")
            .expect("synthetic dir");
        let children = embed["children"].as_array().unwrap();
        assert!(
            children.iter().any(|c| c["id"] == "system.users"),
            "{children:?}"
        );
        assert!(
            !roots.iter().any(|n| n["id"] == "system"),
            "provider root must not appear: {roots:?}"
        );
    }

    /// Platform console product: the whole navigation scope is the platform
    /// application (v7 — no application binding on the session).
    fn platform_product_registry(
        apps: &crate::app_catalog::AppCatalog,
    ) -> SharedProductRegistry {
        Arc::new(ProductRegistry::from_catalog(
            ProductCatalog::build(
                vec![Product {
                    id: PLATFORM_PRODUCT.into(),
                    title: "Platform".into(),
                    apps: vec![crate::app_catalog::PLATFORM_APP_KEY.into()],
                    home_path: "/dashboard".into(),
                    ..Default::default()
                }],
                apps,
            )
            .expect("products"),
        ))
    }

    fn platform_product_actor(id: &str, permissions: &[&str]) -> CurrentUser {
        let mut user = actor(id, permissions, None);
        user.product_id = Some(PLATFORM_PRODUCT.into());
        user
    }

    fn platform_menu(id: &str) -> MenuRecord {
        MenuRecord {
            id: id.into(),
            parent_id: None,
            title: id.into(),
            menu_type: "menu".into(),
            owner_id: Some(crate::MODULE_ID.into()),
            ..Default::default()
        }
    }

    fn platform_app_catalog() -> crate::app_catalog::SharedAppCatalog {
        let apps = crate::app_catalog::AppCatalog::build(
            &[
                forge_kernel::module::ModuleDescriptor::new(crate::MODULE_ID)
                    .module_kind(forge_kernel::module::ModuleKind::Platform),
            ],
            &[(
                crate::MODULE_ID.into(),
                crate::platform_application_surface(),
            )],
        )
        .expect("app catalog");
        Arc::new(apps)
    }

    fn empty_shell_resolver() -> crate::SharedShellResolver {
        let catalog: Arc<dyn crate::catalog::CatalogStore> = crate::catalog::MemoryCatalog::shared();
        Arc::new(crate::ShellResolver::new(
            Arc::new(crate::AppShellIndex::default()),
            Arc::new(crate::product_catalog::ProductRegistry::from_catalog(crate::product_catalog::ProductCatalog::default())),
            catalog,
            crate::tenant::TenantScope::Single,
            std::time::Duration::from_secs(60),
        ))
    }

    /// The permission tree is the full menu forest, buttons included, so the
    /// role editor can grant node-level permissions.
    #[tokio::test]
    async fn permission_tree_includes_buttons() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog
            .save_menu(MenuRecord {
                id: "orders".into(),
                title: "Orders".into(),
                menu_type: "dir".into(),
                sort: 1,
                ..Default::default()
            })
            .await
            .unwrap();
        catalog
            .save_menu(MenuRecord {
                id: "orders.list".into(),
                title: "Orders".into(),
                menu_type: "menu".into(),
                parent_id: Some("orders".into()),
                permission: Some("orders.access".into()),
                sort: 1,
                ..Default::default()
            })
            .await
            .unwrap();
        catalog
            .save_menu(MenuRecord {
                id: "orders.create".into(),
                title: "Create".into(),
                menu_type: "button".into(),
                parent_id: Some("orders.list".into()),
                permission: Some("orders.create".into()),
                sort: 1,
                ..Default::default()
            })
            .await
            .unwrap();

        let out = permission_tree(admin(), State(catalog)).await.unwrap();
        let root = &out.0["data"][0];
        assert_eq!(root["id"], "orders");
        assert_eq!(root["children"][0]["id"], "orders.list");
        assert_eq!(root["children"][0]["children"][0]["id"], "orders.create");
        assert_eq!(root["children"][0]["children"][0]["menu_type"], "button");
    }

    #[tokio::test]
    async fn permission_tree_requires_role_access() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let err = errors(permission_tree(actor("u1", &[], None), State(catalog)).await).await;
        assert!(err.contains("missing permission"), "{err}");
    }

    /// A permission change on a node re-materializes every holder.
    #[tokio::test]
    async fn menu_permission_change_resyncs_holders() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        catalog
            .save_menu(menu("orders", Some("orders.access")))
            .await
            .unwrap();
        catalog
            .save_role(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                id: "r1".into(),
                name: "ops".into(),
                menu_ids: vec!["orders".into()],
                ..Default::default()
            })
            .await
            .unwrap();
        users.save(account("u1", &["orders.access"])).await.unwrap();
        catalog
            .save_membership(crate::catalog::active_membership(
                "u1",
                forge_kernel::core::SINGLE_TENANT_ID,
                vec!["r1".into()],
                None,
            ))
            .await
            .unwrap();

        let _ = save_menu_put(
            admin(),
            Path("orders".into()),
            State(catalog.clone()),
            State(platform_app_catalog()),
            State(users.clone()),
            State(inv()),
            State(published()),
            State(scope()),
            State(audit()),
            Json(MenuWrite {
                parent_id: None,
                title: "Orders".into(),
                menu_type: "menu".into(),
                path: Some("/orders".into()),
                component_key: Some("orders".into()),
                permission: Some("orders.read".into()),
                ..default_write()
            }),
        )
        .await
        .unwrap();

        assert_eq!(
            users.find_by_id("u1").await.unwrap().unwrap().permissions,
            vec!["orders.read".to_string()]
        );
    }

    /// A node may only publish a code from the catalog: anything else (including
    /// `*`) would be materialized for every holder, bypassing role validation.
    #[tokio::test]
    async fn create_rejects_foreign_menu_permission() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        for (code, expected) in [
            (
                "system.user.delete",
                "menu.permission.unknown:system.user.delete",
            ),
            ("*", "menu.permission.invalid"),
        ] {
            let err = errors(
                save_menu(
                    admin(),
                    State(catalog.clone()),
                    State(platform_app_catalog()),
                    State(published()),
                    State(scope()),
                    State(audit()),
                    Json(MenuWrite {
                        title: "Users".into(),
                        menu_type: "menu".into(),
                        path: Some("/users".into()),
                        component_key: Some("users".into()),
                        permission: Some(code.into()),
                        ..default_write()
                    }),
                )
                .await,
            )
            .await;
            assert!(err.contains(expected), "{code}: {err}");
        }
        assert!(catalog.list_menus().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn create_accepts_published_menu_permission() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let out = save_menu(
            admin(),
            State(catalog.clone()),
            State(platform_app_catalog()),
            State(published()),
            State(scope()),
            State(audit()),
            Json(MenuWrite {
                title: "Orders".into(),
                menu_type: "menu".into(),
                path: Some("/orders".into()),
                component_key: Some("orders".into()),
                permission: Some("orders.access".into()),
                ..default_write()
            }),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["permission"], "orders.access");
    }

    /// The same rule on update, and a rejected write never persists.
    #[tokio::test]
    async fn put_rejects_foreign_menu_permission() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        catalog
            .save_menu(menu("orders", Some("orders.access")))
            .await
            .unwrap();
        for (code, expected) in [
            (
                "system.user.delete",
                "menu.permission.unknown:system.user.delete",
            ),
            ("*", "menu.permission.invalid"),
        ] {
            let err = errors(
                save_menu_put(
                    admin(),
                    Path("orders".into()),
                    State(catalog.clone()),
                    State(platform_app_catalog()),
                    State(users.clone()),
                    State(inv()),
                    State(published()),
                    State(scope()),
                    State(audit()),
                    Json(MenuWrite {
                        title: "Orders".into(),
                        menu_type: "menu".into(),
                        path: Some("/orders".into()),
                        component_key: Some("orders".into()),
                        permission: Some(code.into()),
                        ..default_write()
                    }),
                )
                .await,
            )
            .await;
            assert!(err.contains(expected), "{code}: {err}");
        }
        let stored = catalog.list_menus().await.unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].permission.as_deref(), Some("orders.access"));
    }

    #[tokio::test]
    async fn put_accepts_published_menu_permission() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        catalog
            .save_menu(menu("orders", Some("orders.access")))
            .await
            .unwrap();
        let out = save_menu_put(
            admin(),
            Path("orders".into()),
            State(catalog.clone()),
            State(platform_app_catalog()),
            State(users),
            State(inv()),
            State(published()),
            State(scope()),
            State(audit()),
            Json(MenuWrite {
                title: "Orders".into(),
                menu_type: "menu".into(),
                path: Some("/orders".into()),
                component_key: Some("orders".into()),
                permission: Some("orders.read".into()),
                ..default_write()
            }),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["permission"], "orders.read");
    }

    /// Directories still carry no permission code at all.
    #[tokio::test]
    async fn dir_still_rejects_any_menu_permission() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let err = errors(
            save_menu(
                admin(),
                State(catalog),
                State(platform_app_catalog()),
                State(published()),
                State(scope()),
                State(audit()),
                Json(MenuWrite {
                    title: "System".into(),
                    menu_type: "dir".into(),
                    permission: Some("orders.access".into()),
                    ..default_write()
                }),
            )
            .await,
        )
        .await;
        assert!(err.contains("menu.dir.permission_forbidden"), "{err}");
    }

    /// Deleting a node re-materializes the roles that carried it.
    #[tokio::test]
    async fn delete_menu_resyncs_carrying_roles() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        catalog
            .save_menu(menu("orders", Some("orders.access")))
            .await
            .unwrap();
        catalog
            .save_role(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                id: "r1".into(),
                name: "ops".into(),
                menu_ids: vec!["orders".into()],
                ..Default::default()
            })
            .await
            .unwrap();
        users.save(account("u1", &["orders.access"])).await.unwrap();
        catalog
            .save_membership(crate::catalog::active_membership(
                "u1",
                forge_kernel::core::SINGLE_TENANT_ID,
                vec!["r1".into()],
                None,
            ))
            .await
            .unwrap();

        let _ = delete_menu(
            admin(),
            Path("orders".into()),
            State(catalog.clone()),
            State(users.clone()),
            State(inv()),
            State(products()),
            State(scope()),
            State(audit()),
        )
        .await
        .unwrap();

        let role = catalog
            .get_role(forge_kernel::core::SINGLE_TENANT_ID.into(), "r1".into())
            .await
            .unwrap()
            .unwrap();
        assert!(role.menu_ids.is_empty());
        assert!(users
            .find_by_id("u1")
            .await
            .unwrap()
            .unwrap()
            .permissions
            .is_empty());
    }

    /// Deleting a node reaches **both** identity domains: a deployment role's
    /// holders are platform memberships, which the tenant path never lists, so
    /// the deployment console would otherwise keep the dropped code.
    #[tokio::test]
    async fn delete_menu_resyncs_deployment_and_tenant_holders() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        catalog
            .save_menu(menu("orders", Some("orders.access")))
            .await
            .unwrap();
        // One business role per domain, both carrying the node.
        catalog
            .save_role(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                id: "t1-ops".into(),
                name: "tenant ops".into(),
                menu_ids: vec!["orders".into()],
                ..Default::default()
            })
            .await
            .unwrap();
        catalog
            .save_role(RoleRecord {
                id: "console-ops".into(),
                scope: RoleScope::Deployment,
                name: "console ops".into(),
                menu_ids: vec!["orders".into()],
                ..Default::default()
            })
            .await
            .unwrap();
        for (id, role) in [("u1", "t1-ops"), ("p1", "console-ops")] {
            users.save(account(id, &["orders.access"])).await.unwrap();
            catalog
                .save_membership(if role == "t1-ops" {
                    crate::catalog::active_membership(
                        id,
                        forge_kernel::core::SINGLE_TENANT_ID,
                        vec![role.into()],
                        None,
                    )
                } else {
                    UserTenantMembership {
                        user_id: id.into(),
                        scope: RoleScope::Deployment,
                        role_ids: vec![role.into()],
                        ..Default::default()
                    }
                })
                .await
                .unwrap();
        }

        let _ = delete_menu(
            admin(),
            Path("orders".into()),
            State(catalog.clone()),
            State(users.clone()),
            State(inv()),
            State(products()),
            State(scope()),
            State(audit()),
        )
        .await
        .unwrap();

        assert!(catalog
            .get_role(forge_kernel::core::SINGLE_TENANT_ID.into(), "t1-ops".into())
            .await
            .unwrap()
            .unwrap()
            .menu_ids
            .is_empty());
        assert!(catalog
            .get_platform_role("console-ops".into())
            .await
            .unwrap()
            .unwrap()
            .menu_ids
            .is_empty());
        for (id, role) in [("u1", "t1-ops"), ("p1", "console-ops")] {
            assert!(
                users
                    .find_by_id(id)
                    .await
                    .unwrap()
                    .unwrap()
                    .permissions
                    .is_empty(),
                "{id} keeps no grant of the deleted node (role {role})"
            );
        }
    }

    /// A menu edit moves the codes derived from the node but not the id, so a
    /// role carrying it must re-materialize its holders in both domains without
    /// any product re-derivation.
    #[tokio::test]
    async fn menu_edit_resyncs_deployment_holders() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users = users();
        catalog
            .save_menu(menu("orders", Some("orders.access")))
            .await
            .unwrap();
        catalog
            .save_role(RoleRecord {
                id: "console-ops".into(),
                scope: RoleScope::Deployment,
                name: "console ops".into(),
                menu_ids: vec!["orders".into()],
                ..Default::default()
            })
            .await
            .unwrap();
        users.save(account("p1", &["orders.access"])).await.unwrap();
        catalog
            .save_membership(UserTenantMembership {
                user_id: "p1".into(),
                scope: RoleScope::Deployment,
                role_ids: vec!["console-ops".into()],
                permissions: vec!["orders.access".into()],
                ..Default::default()
            })
            .await
            .unwrap();

        let _ = save_menu_put(
            platform_admin(),
            Path("orders".into()),
            State(catalog.clone()),
            State(platform_app_catalog()),
            State(users.clone()),
            State(inv()),
            State(published()),
            State(scope()),
            State(audit()),
            Json(MenuWrite {
                title: "Orders".into(),
                menu_type: "menu".into(),
                path: Some("/orders".into()),
                component_key: Some("orders".into()),
                permission: Some("orders.read".into()),
                ..default_write()
            }),
        )
        .await
        .unwrap();

        assert_eq!(
            users.find_by_id("p1").await.unwrap().unwrap().permissions,
            vec!["orders.read".to_string()],
            "the deployment holder carries the edited code, not the old one"
        );
    }

    fn required_scope() -> SharedTenantScope {
        Arc::new(TenantScope::Multi)
    }

    fn tenant_actor(id: &str, permissions: &[&str], tenant: &str) -> CurrentUser {
        let mut user = account(id, permissions);
        user.attrs.insert("tenant", tenant);
        let attrs = user.attrs.clone();
        CurrentUser {
            session_id: "s1".into(),
            user,
            identity: Identity {
                user_id: Some(id.into()),
                entry: None,
                attrs,
                perm_version: 1,
            },

            tenant: forge_auth::TenantBinding::single_default(),
            product_id: Some(SESSION_PRODUCT.into()),
        }
    }

    /// Platform operator (flag authority) inside a selected tenant context.
    fn platform_actor(id: &str, tenant: &str, permissions: &[&str]) -> CurrentUser {
        let mut user = tenant_actor(id, permissions, tenant);
        user.user.is_super_admin = true;
        user
    }

    fn dept(id: &str, tenant: Option<&str>) -> DeptRecord {
        DeptRecord {
            id: id.into(),
            parent_id: None,
            name: id.into(),
            sort: 0,
            status: "active".into(),
            tenant_id: tenant.map(str::to_string),
        }
    }

    fn empty_params() -> BTreeMap<String, String> {
        BTreeMap::new()
    }

    #[tokio::test]
    async fn multi_mode_lists_only_the_actor_tenant_depts() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        for row in [
            dept("d-a", Some("a")),
            dept("d-b", Some("b")),
            dept("d-none", None),
        ] {
            catalog.save_dept(row).await.unwrap();
        }
        let out = list_depts(
            tenant_actor("ops", &["system.dept.access"], "a"),
            State(catalog.clone()),
            State(required_scope()),
            Query(empty_params()),
        )
        .await
        .unwrap();
        assert_eq!(out.0["total"], json!(1));
        assert_eq!(out.0["data"][0]["id"], json!("d-a"));

        // Single mode filters to the reserved `default` tenant only.
        catalog
            .save_dept(dept("d-default", Some("default")))
            .await
            .unwrap();
        let out = list_depts(
            actor("ops", &["system.dept.access"], None),
            State(catalog.clone()),
            State(scope()),
            Query(empty_params()),
        )
        .await
        .unwrap();
        assert_eq!(out.0["total"], json!(1));
        assert_eq!(out.0["data"][0]["id"], json!("d-default"));
    }

    /// The tenant is server-owned: it is stamped from the actor, and a foreign
    /// payload tenant is an isolation attempt.
    #[tokio::test]
    async fn multi_mode_save_dept_stamps_or_rejects_the_tenant() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let out = save_dept(
            tenant_actor("ops", &["system.dept.update"], "a"),
            State(catalog.clone()),
            State(users()),
            State(required_scope()),
            State(audit()),
            Json(dept("d-new", None)),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["tenant_id"], json!("a"));
        let stored = catalog.get_dept("d-new".into()).await.unwrap().unwrap();
        assert_eq!(stored.tenant_id.as_deref(), Some("a"));

        let err = save_dept(
            tenant_actor("ops", &["system.dept.update"], "a"),
            State(catalog.clone()),
            State(users()),
            State(required_scope()),
            State(audit()),
            Json(dept("d-other", Some("b"))),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("tenant_mismatch"), "{err:?}");
    }

    /// The parent link is what the subtree (and every holder's data scope) is
    /// resolved from: a department may not be hung under a foreign or a missing
    /// parent.
    #[tokio::test]
    async fn multi_mode_rejects_a_foreign_or_missing_parent_dept() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog.save_dept(dept("d-a", Some("a"))).await.unwrap();
        catalog.save_dept(dept("d-b", Some("b"))).await.unwrap();
        for parent in ["d-b", "d-ghost"] {
            let mut row = dept("d-new", None);
            row.parent_id = Some(parent.into());
            let err = save_dept(
                tenant_actor("ops", &["system.dept.update"], "a"),
                State(catalog.clone()),
                State(users()),
                State(required_scope()),
                State(audit()),
                Json(row),
            )
            .await
            .unwrap_err();
            assert!(
                format!("{err:?}").contains("dept.parent.invalid"),
                "{parent}: {err:?}"
            );
            assert!(catalog.get_dept("d-new".into()).await.unwrap().is_none());
        }

        // A parent of the actor's own tenant is accepted.
        let mut row = dept("d-child", None);
        row.parent_id = Some("d-a".into());
        let out = save_dept(
            tenant_actor("ops", &["system.dept.update"], "a"),
            State(catalog.clone()),
            State(users()),
            State(required_scope()),
            State(audit()),
            Json(row),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["parent_id"], json!("d-a"));
    }

    /// Same tolerance as a user's `dept_id`: an unchanged stored parent (a row
    /// from before the required-mode flip) must not freeze its department, while
    /// re-pointing it at another tenant's department is still refused.
    #[tokio::test]
    async fn multi_mode_stored_parent_does_not_block_edits() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog.save_dept(dept("d-stored", None)).await.unwrap();
        catalog.save_dept(dept("d-b", Some("b"))).await.unwrap();
        let mut child = dept("d-child", Some("a"));
        child.parent_id = Some("d-stored".into());
        catalog.save_dept(child).await.unwrap();

        let mut edit = dept("d-child", Some("a"));
        edit.parent_id = Some("d-stored".into());
        edit.name = "renamed".into();
        let out = save_dept(
            tenant_actor("ops", &["system.dept.update"], "a"),
            State(catalog.clone()),
            State(users()),
            State(required_scope()),
            State(audit()),
            Json(edit),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["name"], json!("renamed"));

        let mut moved = dept("d-child", Some("a"));
        moved.parent_id = Some("d-b".into());
        let err = save_dept(
            tenant_actor("ops", &["system.dept.update"], "a"),
            State(catalog.clone()),
            State(users()),
            State(required_scope()),
            State(audit()),
            Json(moved),
        )
        .await
        .unwrap_err();
        assert!(
            format!("{err:?}").contains("dept.parent.invalid"),
            "{err:?}"
        );
        assert_eq!(
            catalog
                .get_dept("d-child".into())
                .await
                .unwrap()
                .unwrap()
                .parent_id
                .as_deref(),
            Some("d-stored")
        );
    }

    /// Off mode has no tenants to compare, but a dangling parent still detaches
    /// the department from the tree, so existence is enforced there too.
    #[tokio::test]
    async fn single_mode_requires_an_existing_parent_dept() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let mut row = dept("d-new", None);
        row.parent_id = Some("d-ghost".into());
        let err = save_dept(
            admin(),
            State(catalog.clone()),
            State(users()),
            State(scope()),
            State(audit()),
            Json(row),
        )
        .await
        .unwrap_err();
        assert!(
            format!("{err:?}").contains("dept.parent.invalid"),
            "{err:?}"
        );
        assert!(catalog.get_dept("d-new".into()).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn multi_mode_cannot_overwrite_a_foreign_dept() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog.save_dept(dept("d-b", Some("b"))).await.unwrap();
        let mut hijack = dept("d-b", Some("b"));
        hijack.name = "hijacked".into();
        let err = save_dept(
            tenant_actor("ops", &["system.dept.update"], "a"),
            State(catalog.clone()),
            State(users()),
            State(required_scope()),
            State(audit()),
            Json(hijack),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("NotFound"), "{err:?}");
        assert_eq!(
            catalog.get_dept("d-b".into()).await.unwrap().unwrap().name,
            "d-b"
        );
    }

    #[tokio::test]
    async fn multi_mode_delete_dept_cross_tenant_is_not_found() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog.save_dept(dept("d-b", Some("b"))).await.unwrap();
        let err = delete_dept(
            tenant_actor("ops", &["system.dept.delete"], "a"),
            Path("d-b".into()),
            State(catalog.clone()),
            State(users()),
            State(inv()),
            State(required_scope()),
            State(audit()),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("NotFound"), "{err:?}");
        assert!(catalog.get_dept("d-b".into()).await.unwrap().is_some());
    }

    /// Single mode always stamps `default` on write.
    #[tokio::test]
    async fn single_mode_edit_stamps_default_tenant() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog
            .save_dept(dept(
                "d-default",
                Some(forge_kernel::core::SINGLE_TENANT_ID),
            ))
            .await
            .unwrap();
        let mut edit = dept("d-default", None);
        edit.name = "renamed".into();
        let out = save_dept(
            admin(),
            State(catalog.clone()),
            State(users()),
            State(scope()),
            State(audit()),
            Json(edit),
        )
        .await
        .unwrap();
        assert_eq!(
            out.0["data"]["tenant_id"],
            json!(forge_kernel::core::SINGLE_TENANT_ID)
        );
        assert_eq!(
            catalog
                .get_dept("d-default".into())
                .await
                .unwrap()
                .unwrap()
                .tenant_id
                .as_deref(),
            Some(forge_kernel::core::SINGLE_TENANT_ID)
        );
    }

    /// Deleting a department also drops it from every role's custom scope and
    /// re-materializes the holders, so no session keeps a scope naming a row that
    /// no longer exists.
    #[tokio::test]
    async fn dept_delete_strips_role_scopes_and_resyncs_holders() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog
            .save_menu(menu("orders", Some("orders.access")))
            .await
            .unwrap();
        catalog
            .save_dept(dept("d1", Some(forge_kernel::core::SINGLE_TENANT_ID)))
            .await
            .unwrap();
        catalog
            .save_role(RoleRecord {
                tenant_id: Some(forge_kernel::core::SINGLE_TENANT_ID.into()),
                id: "r-custom".into(),
                name: "custom".into(),
                menu_ids: vec!["orders".into()],
                data_scope: DataScope::Custom,
                dept_ids: vec!["d1".into()],
                status: RoleStatus::Active,
                ..Default::default()
            })
            .await
            .unwrap();
        let users = users();
        users.save(account("u1", &["orders.access"])).await.unwrap();
        catalog
            .save_membership(crate::catalog::active_membership(
                "u1",
                forge_kernel::core::SINGLE_TENANT_ID,
                vec!["r-custom".into()],
                None,
            ))
            .await
            .unwrap();
        let inv = Arc::new(CountingInv::default());

        let _ = delete_dept(
            admin(),
            Path("d1".into()),
            State(catalog.clone()),
            State(users.clone()),
            State(inv.clone()),
            State(scope()),
            State(audit()),
        )
        .await
        .unwrap();

        let role = catalog
            .get_role(
                forge_kernel::core::SINGLE_TENANT_ID.into(),
                "r-custom".into(),
            )
            .await
            .unwrap()
            .unwrap();
        assert!(role.dept_ids.is_empty());
        let stored = users.find_by_id("u1").await.unwrap().unwrap();
        assert_eq!(stored.attrs.get(crate::SCOPE_ATTR), Some("custom"));
        assert_eq!(stored.attrs.get(crate::SCOPE_DEPTS_ATTR), None);
        assert_eq!(inv.revokes(), 1);
    }

    /// Shared configuration (roles, menus) is visible to every tenant, so in
    /// required mode only a platform administrator may write it.
    #[tokio::test]
    async fn multi_mode_reserves_shared_writes_to_platform_admins() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        catalog
            .save_menu(menu("orders", Some("orders.access")))
            .await
            .unwrap();
        let users = users();
        let write_menu = || MenuWrite {
            title: "Orders".into(),
            menu_type: "menu".into(),
            path: Some("/orders".into()),
            component_key: Some("orders".into()),
            ..default_write()
        };

        let saves = [
            errors(
                save_menu(
                    tenant_actor("ops", &["system.menu.update"], "a"),
                    State(catalog.clone()),
                    State(platform_app_catalog()),
                    State(published()),
                    State(required_scope()),
                    State(audit()),
                    Json(write_menu()),
                )
                .await,
            )
            .await,
            errors(
                save_menu_put(
                    tenant_actor("ops", &["system.menu.update"], "a"),
                    Path("orders".into()),
                    State(catalog.clone()),
                    State(platform_app_catalog()),
                    State(users.clone()),
                    State(inv()),
                    State(published()),
                    State(required_scope()),
                    State(audit()),
                    Json(write_menu()),
                )
                .await,
            )
            .await,
            errors(
                delete_menu(
                    tenant_actor("ops", &["system.menu.delete"], "a"),
                    Path("orders".into()),
                    State(catalog.clone()),
                    State(users.clone()),
                    State(inv()),
                    State(products()),
                    State(required_scope()),
                    State(audit()),
                )
                .await,
            )
            .await,
            errors(
                reorder_menus(
                    tenant_actor("ops", &["system.menu.update"], "a"),
                    State(catalog.clone()),
                    State(required_scope()),
                    State(audit()),
                    Json(ReorderMenus {
                        parent_id: None,
                        ordered_ids: vec!["orders".into()],
                    }),
                )
                .await,
            )
            .await,
        ];
        for err in saves {
            assert!(err.contains("platform_admin_required"), "{err}");
        }

        // Roles are tenant-owned (ADR-031 §5): a tenant administrator manages its
        // own tenant's roles without platform authority, and the role lands in
        // that tenant only.
        assign_products(&catalog, "a", &[SESSION_PRODUCT]).await;
        let created = save_role(
            tenant_actor("ops", &["system.role.update"], "a"),
            State(catalog.clone()),
            State(published()),
            State(products()),
            State(required_scope()),
            State(audit()),
            Json(RoleRecord {
                name: "ops".into(),
                ..Default::default()
            }),
        )
        .await
        .expect("tenant admin role create");
        let role_id = created.0["data"]["id"].as_str().unwrap().to_string();
        assert_eq!(created.0["data"]["tenant_id"], "a");
        assert!(catalog
            .get_role("a".into(), role_id.clone())
            .await
            .unwrap()
            .is_some());
        assert!(catalog
            .get_role("b".into(), role_id)
            .await
            .unwrap()
            .is_none());
        // The platform administrator (wildcard) may still write, and the write
        // lands in the shared catalog.
        let out = save_menu(
            platform_actor("root", "a", &["*"]),
            State(catalog.clone()),
            State(platform_app_catalog()),
            State(published()),
            State(required_scope()),
            State(audit()),
            Json(write_menu()),
        )
        .await
        .unwrap();
        assert_eq!(out.0["data"]["title"], json!("Orders"));
    }

    fn default_write() -> MenuWrite {
        MenuWrite {
            parent_id: None,
            title: String::new(),
            title_i18n: Default::default(),
            menu_type: "menu".into(),
            path: None,
            component_key: None,
            permission: None,
            icon: None,
            redirect: None,
            active_path: None,
            link_url: None,
            iframe: false,
            enabled: true,
            visible: true,
            keep_alive: true,
            fixed_tab: false,
            hide_tab: false,
            always_show: true,
            badge_dot: false,
            badge_text: None,
            query_params: Default::default(),
            description: None,
            sort: 0,
        }
    }
}
