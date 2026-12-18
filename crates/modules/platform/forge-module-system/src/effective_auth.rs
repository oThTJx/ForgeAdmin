//! Effective permissions computed per request from shell ceiling ∩ role grants
//! (design §4.1 / §5.2). The persisted account/session permission snapshot is
//! never the authority for admin requests.

use crate::catalog::{CatalogStore, MembershipStatus};
use crate::product_catalog::ProductCatalog;
use crate::role_model::RoleStatus;
use crate::tenant_rbac::{ceiling, effective_menus, effective_permissions, ShellScope};
use forge_auth::{IdentityDomain, SessionRecord, SessionScope, TenantBinding, UserAccount};
use std::collections::BTreeSet;

/// Resolve effective permission codes for an authenticated admin session.
///
/// - super admin on the control shell: `{"*"}`
/// - deployment shell: active deployment roles ∩ `expand(base) ∪ expand(control)`
/// - tenant_base: active tenant roles ∩ `expand(base)`
/// - product(P): active tenant roles ∩ (`expand(base) ∪ expand(caps(P))`)
/// - Owner: the whole current shell ceiling
pub async fn resolve_effective_permissions(
    catalog: &dyn CatalogStore,
    products: &ProductCatalog,
    user: &UserAccount,
    session: &SessionRecord,
) -> Result<Vec<String>, String> {
    if user.is_super_admin && session.scope == SessionScope::Control {
        return Ok(vec!["*".to_string()]);
    }
    let menus = catalog.list_menus().await?;
    let (shell_ceiling, is_owner, raw_grants): (BTreeSet<String>, bool, Vec<String>) =
        match session.identity_domain {
            IdentityDomain::Deployment => {
                if session.scope != SessionScope::Control {
                    return Ok(Vec::new());
                }
                let shell = ceiling(ShellScope::Control, &menus, &[]);
                let membership = catalog
                    .list_platform_memberships()
                    .await?
                    .into_iter()
                    .find(|m| m.user_id == user.id && m.status == MembershipStatus::Active);
                let held: BTreeSet<String> = membership
                    .map(|m| m.role_ids.into_iter().collect())
                    .unwrap_or_default();
                let roles = catalog.list_platform_roles().await?;
                let mut raw = Vec::new();
                for role in roles {
                    if role.status == RoleStatus::Active && held.contains(&role.id) {
                        raw.extend(role.menu_ids);
                    }
                }
                (shell, false, raw)
            }
            IdentityDomain::Tenant => {
                let TenantBinding::Tenant { tenant_id } = &session.tenant else {
                    return Ok(Vec::new());
                };
                let shell = match session.scope {
                    SessionScope::Control => return Ok(Vec::new()),
                    SessionScope::TenantBase => ceiling(ShellScope::TenantBase, &menus, &[]),
                    SessionScope::Product => {
                        let Some(product_id) = session.product_id.as_deref() else {
                            return Ok(Vec::new());
                        };
                        let Some(product) = products.get(product_id) else {
                            return Ok(Vec::new());
                        };
                        let assigned = catalog.list_tenant_products(tenant_id.clone()).await?;
                        if !assigned.iter().any(|id| id == product_id) {
                            return Ok(Vec::new());
                        }
                        ceiling(ShellScope::Product, &menus, &product.capability_menu_ids)
                    }
                };
                let membership = catalog
                    .get_membership(user.id.clone(), tenant_id.clone())
                    .await?
                    .filter(|m| m.status == MembershipStatus::Active);
                let held: BTreeSet<String> = membership
                    .as_ref()
                    .map(|m| m.role_ids.iter().cloned().collect())
                    .unwrap_or_default();
                let owner_id = crate::owner::owner_role_id(tenant_id);
                let is_owner = held.contains(&owner_id);
                let roles = catalog.list_roles(tenant_id.clone()).await?;
                let mut raw = Vec::new();
                for role in roles {
                    if role.status == RoleStatus::Active && held.contains(&role.id) {
                        raw.extend(role.menu_ids);
                    }
                }
                (shell, is_owner, raw)
            }
        };
    let effective = effective_menus(&raw_grants, is_owner, &shell_ceiling);
    Ok(effective_permissions(&effective, &menus)
        .into_iter()
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_catalog::AppCatalog;
    use crate::catalog::{
        active_membership, MembershipStore, MemoryCatalog, MenuRecord, MenuStore, RoleRecord,
        RoleScope, RoleStore, TenantStore, UserTenantMembership,
    };
    use crate::product_catalog::{Product, ProductCatalog};
    use crate::MenuSurface;
    use forge_admin_runtime::{ApplicationSurface, ShellIncludes};
    use forge_auth::{SessionRecord, TenantBinding, UserAccount, UserStatus};
    use forge_kernel::core::AttrMap;
    use forge_kernel::module::{ModuleDescriptor, ModuleKind};

    fn account(is_super_admin: bool) -> UserAccount {
        UserAccount {
            id: "u1".into(),
            username: "u1".into(),
            password: String::new(),
            status: UserStatus::Active,
            permissions: vec!["stale.snapshot".into()],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec![],
            locale: "en-US".into(),
            is_super_admin,
        }
    }

    fn menu(
        id: &str,
        parent: Option<&str>,
        menu_type: &str,
        surface: MenuSurface,
        permission: &str,
    ) -> MenuRecord {
        MenuRecord {
            id: id.into(),
            parent_id: parent.map(str::to_string),
            title: id.into(),
            menu_type: menu_type.into(),
            permission: Some(permission.into()),
            surface,
            ..Default::default()
        }
    }

    async fn catalog() -> MemoryCatalog {
        let catalog = MemoryCatalog::new();
        for m in [
            menu(
                "system.users",
                None,
                "menu",
                MenuSurface::Base,
                "system.user.access",
            ),
            menu(
                "button:system.user.create",
                Some("system.users"),
                "button",
                MenuSurface::Base,
                "system.user.create",
            ),
            menu(
                "system.tenants",
                None,
                "menu",
                MenuSurface::Control,
                "system.tenant.access",
            ),
            menu(
                "button:system.tenant.create",
                Some("system.tenants"),
                "button",
                MenuSurface::Control,
                "system.tenant.create",
            ),
            menu(
                "biz.mall.orders",
                None,
                "menu",
                MenuSurface::Capability,
                "mall.access",
            ),
            menu(
                "button:mall.order.refund",
                Some("biz.mall.orders"),
                "button",
                MenuSurface::Capability,
                "mall.order.refund",
            ),
            menu(
                "biz.crm.customers",
                None,
                "menu",
                MenuSurface::Capability,
                "crm.access",
            ),
        ] {
            catalog.save_menu(m).await.unwrap();
        }
        catalog
    }

    fn apps() -> AppCatalog {
        let descriptors = vec![
            ModuleDescriptor::new("forge.module.system").module_kind(ModuleKind::Platform),
            ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App),
            ModuleDescriptor::new("forge.module.crm").module_kind(ModuleKind::App),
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
                surface("forge.module.crm"),
            ],
        )
        .unwrap()
    }

    fn products() -> ProductCatalog {
        ProductCatalog::build(
            vec![
                Product {
                    id: "p1".into(),
                    title: "P1".into(),
                    apps: vec!["forge.app.mall".into()],
                    capability_menu_ids: vec!["biz.mall.orders".into()],
                    ..Default::default()
                },
                Product {
                    id: "p2".into(),
                    title: "P2".into(),
                    apps: vec!["forge.app.crm".into()],
                    capability_menu_ids: vec!["biz.crm.customers".into()],
                    ..Default::default()
                },
            ],
            &apps(),
        )
        .unwrap()
    }

    fn session(
        _scope: SessionScope,
        tenant: TenantBinding,
        product: Option<&str>,
    ) -> SessionRecord {
        SessionRecord::build(
            "s1",
            "u1",
            vec!["stale.snapshot".into()],
            1,
            Some("admin".into()),
            0,
            None,
            tenant,
            product.map(str::to_string),
        )
        .unwrap()
    }

    #[tokio::test]
    async fn super_admin_on_control_holds_wildcard() {
        let catalog = catalog().await;
        let products = products();
        let perms = resolve_effective_permissions(
            &catalog,
            &products,
            &account(true),
            &session(SessionScope::Control, TenantBinding::Global, None),
        )
        .await
        .unwrap();
        assert_eq!(perms, vec!["*".to_string()]);
    }

    #[tokio::test]
    async fn deployment_admin_uses_control_ceiling_grants_only() {
        let catalog = catalog().await;
        let products = products();
        catalog
            .save_role(RoleRecord {
                id: "deploy".into(),
                scope: RoleScope::Deployment,
                name: "deploy".into(),
                menu_ids: vec!["system.users".into(), "system.tenants".into()],
                ..Default::default()
            })
            .await
            .unwrap();
        catalog
            .save_membership(UserTenantMembership {
                user_id: "u1".into(),
                scope: RoleScope::Deployment,
                role_ids: vec!["deploy".into()],
                ..Default::default()
            })
            .await
            .unwrap();
        let perms = resolve_effective_permissions(
            &catalog,
            &products,
            &account(false),
            &session(SessionScope::Control, TenantBinding::Global, None),
        )
        .await
        .unwrap();
        let set: BTreeSet<_> = perms.into_iter().collect();
        assert_eq!(
            set,
            BTreeSet::from([
                "system.user.access".to_string(),
                "system.tenant.access".to_string()
            ])
        );
        assert!(!set.contains("system.user.create"));
    }

    #[tokio::test]
    async fn owner_gets_only_current_product_ceiling() {
        let catalog = catalog().await;
        let products = products();
        catalog
            .save_role(RoleRecord {
                id: "owner".into(),
                scope: RoleScope::Tenant,
                tenant_id: Some("default".into()),
                system: true,
                name: "Owner".into(),
                menu_ids: vec![],
                ..Default::default()
            })
            .await
            .unwrap();
        catalog
            .save_membership(active_membership(
                "u1",
                "default",
                vec!["owner".into()],
                None,
            ))
            .await
            .unwrap();
        catalog
            .update_tenant_with_products(
                crate::catalog::TenantRecord {
                    id: "default".into(),
                    name: "Default".into(),
                    status: crate::catalog::TenantStatus::Active,
                    description: None,
                    created_at: 0,
                    updated_at: 0,
                },
                vec!["p1".into(), "p2".into()],
            )
            .await
            .unwrap();
        let p1 = resolve_effective_permissions(
            &catalog,
            &products,
            &account(false),
            &session(
                SessionScope::Product,
                TenantBinding::tenant("default"),
                Some("p1"),
            ),
        )
        .await
        .unwrap();
        let set: BTreeSet<_> = p1.into_iter().collect();
        assert!(set.contains("system.user.access"));
        assert!(set.contains("mall.access"));
        assert!(set.contains("mall.order.refund"));
        assert!(!set.contains("crm.access"));
        assert!(!set.contains("system.tenant.access"));

        let base = resolve_effective_permissions(
            &catalog,
            &products,
            &account(false),
            &session(
                SessionScope::TenantBase,
                TenantBinding::tenant("default"),
                None,
            ),
        )
        .await
        .unwrap();
        let set: BTreeSet<_> = base.into_iter().collect();
        assert!(set.contains("system.user.access"));
        assert!(!set.contains("mall.access"));
        assert!(!set.contains("system.tenant.access"));
    }

    #[tokio::test]
    async fn page_only_grant_does_not_imply_button_permission() {
        let catalog = catalog().await;
        let products = products();
        catalog
            .save_role(RoleRecord {
                id: "ops".into(),
                scope: RoleScope::Tenant,
                tenant_id: Some("default".into()),
                name: "ops".into(),
                menu_ids: vec!["system.users".into(), "biz.mall.orders".into()],
                ..Default::default()
            })
            .await
            .unwrap();
        catalog
            .save_membership(active_membership("u1", "default", vec!["ops".into()], None))
            .await
            .unwrap();
        catalog
            .update_tenant_with_products(
                crate::catalog::TenantRecord {
                    id: "default".into(),
                    name: "Default".into(),
                    status: crate::catalog::TenantStatus::Active,
                    description: None,
                    created_at: 0,
                    updated_at: 0,
                },
                vec!["p1".into()],
            )
            .await
            .unwrap();
        let perms = resolve_effective_permissions(
            &catalog,
            &products,
            &account(false),
            &session(
                SessionScope::Product,
                TenantBinding::tenant("default"),
                Some("p1"),
            ),
        )
        .await
        .unwrap();
        let set: BTreeSet<_> = perms.into_iter().collect();
        assert!(set.contains("system.user.access"));
        assert!(set.contains("mall.access"));
        assert!(!set.contains("system.user.create"));
        assert!(!set.contains("mall.order.refund"));
        assert!(!set.contains("crm.access"));
    }
}
