//! Boot-time product bootstrap: the single-tenant assignment and the
//! product-derived system roles.
//!
//! Runs on **every** boot, after the seeds and after the "catalog is never
//! empty" gate (`host::require_product_catalog`), so there is always at least one
//! product to derive and the menu ceiling is built from the seeded menus.
//!
//! Two derivations, both idempotent — an unchanged deployment writes nothing at
//! all (no `updated_at` bump, no holder resync), so a second boot is a no-op:
//!
//! 1. **single mode**: the reserved `default` tenant holds the whole catalog
//!    (`tenant_provision::align_single_tenant_products`). The row is created when
//!    absent (a boot without seeds still comes up entitled) and left untouched
//!    otherwise.
//! 2. **every catalog product** derives its system roles
//!    (`role_product::sync_product_system_roles`): the deployment role
//!    `sys:{product}` always, and `{tenant}:sys:{product}` for every tenant the
//!    product is assigned to — in single mode that is `default`, which step 1
//!    just aligned.
//!
//! Multi mode derives the same deployment roles and the tenant roles of tenants
//! already assigned to a product, but never changes an assignment: there,
//! assignments are operator data.

use crate::config::TenantMode;
use forge_auth::UserDirectory;
use forge_kernel::core::SessionInvalidation;
use forge_module_system::{AppCatalog, CatalogStore, HostedFeatures, ProductCatalog};

pub(crate) struct ProductBootstrapInput<'a> {
    pub tenant_mode: TenantMode,
    pub catalog: &'a dyn CatalogStore,
    pub users: &'a dyn UserDirectory,
    pub invalidation: &'a dyn SessionInvalidation,
    pub apps: &'a AppCatalog,
    pub hosted: &'a HostedFeatures,
    /// Boot snapshot: the catalog the seeded products and every assignment are
    /// derived from.
    pub products: &'a ProductCatalog,
}

/// Derive the boot product state and return the number of system roles written
/// (`0` on a boot whose content is already materialized).
pub(crate) async fn run(input: ProductBootstrapInput<'_>) -> Result<usize, String> {
    let ProductBootstrapInput {
        tenant_mode,
        catalog,
        users,
        invalidation,
        apps,
        hosted,
        products,
    } = input;
    if tenant_mode == TenantMode::Single {
        // The reserved tenant precedes the tenant-domain role derivation: the
        // tenant system roles of step 2 are derived from this assignment.
        forge_module_system::tenant_provision::align_single_tenant_products(
            catalog,
            forge_module_system::tenant_provision::single_tenant_product_ids(products),
        )
        .await?;
    }
    let mut written = 0;
    for product in products.entries() {
        written += forge_module_system::role_product::sync_product_system_roles(
            catalog,
            users,
            invalidation,
            apps,
            hosted,
            product,
        )
        .await?;
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_admin_runtime::{ApplicationSurface, ShellIncludes};
    use forge_auth::{MemoryUserDirectory, UserAccount, UserStatus};
    use forge_kernel::core::{AttrMap, NoopSessionInvalidation, SINGLE_TENANT_ID};
    use forge_kernel::module::{ModuleDescriptor, ModuleKind};
    use forge_module_system::role_product::{deployment_system_role_id, tenant_system_role_id};
    use forge_module_system::{
        MembershipStore, MemoryCatalog, MenuRecord, MenuStore, Product, RoleScope, RoleStore,
        TenantRecord, TenantStatus, TenantStore, UserTenantMembership,
    };

    /// Two owners, so an `all`-ceiling product has known menu nodes.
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

    async fn seeded_catalog() -> MemoryCatalog {
        let catalog = MemoryCatalog::new();
        for (id, owner) in [
            ("system.users", "forge.module.system"),
            ("mall.orders", "forge.module.mall"),
        ] {
            catalog
                .save_menu(MenuRecord {
                    id: id.into(),
                    title: id.into(),
                    menu_type: "menu".into(),
                    owner_id: Some(owner.into()),
                    permission: Some(format!("{id}.access")),
                    enabled: true,
                    ..Default::default()
                })
                .await
                .unwrap();
        }
        catalog
    }

    /// The seed shape: every menu of the product's applications.
    fn products_of(ids: &[(&str, &str)]) -> ProductCatalog {
        let products = ids
            .iter()
            .map(|(id, app)| Product {
                id: (*id).into(),
                title: (*id).into(),
                apps: vec![(*app).into()],
                ..Default::default()
            })
            .collect();
        ProductCatalog::build(products, &apps()).expect("products")
    }

    fn tenant(id: &str) -> TenantRecord {
        TenantRecord {
            id: id.into(),
            name: id.into(),
            status: TenantStatus::Active,
            description: None,
            created_at: 1,
            updated_at: 1,
        }
    }

    /// One boot; returns the system roles written.
    async fn boot(
        mode: TenantMode,
        catalog: &MemoryCatalog,
        users: &MemoryUserDirectory,
        products: &ProductCatalog,
    ) -> usize {
        let (apps, hosted) = (apps(), HostedFeatures::default());
        run(ProductBootstrapInput {
            tenant_mode: mode,
            catalog,
            users,
            invalidation: &NoopSessionInvalidation,
            apps: &apps,
            hosted: &hosted,
            products,
        })
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn single_boot_entitles_the_reserved_tenant_and_derives_both_domains() {
        let catalog = seeded_catalog().await;
        let users = MemoryUserDirectory::new();
        // One deployment role + one tenant role per product.
        let products = products_of(&[
            ("commerce.suite", "forge.app.mall"),
            ("platform.console", "forge.app.platform"),
        ]);

        let written = boot(TenantMode::Single, &catalog, &users, &products).await;

        assert_eq!(written, 4, "two domains per product");
        let reserved = catalog
            .get_tenant(SINGLE_TENANT_ID.into())
            .await
            .unwrap()
            .expect("reserved tenant created by the bootstrap");
        assert_eq!(reserved.name, "Default");
        assert_eq!(reserved.status, TenantStatus::Active);
        assert_eq!(
            catalog.list_tenant_products(SINGLE_TENANT_ID.into()).await.unwrap(),
            vec!["commerce.suite".to_string(), "platform.console".to_string()],
            "single mode: the reserved tenant holds the whole catalog"
        );
        for product in ["commerce.suite", "platform.console"] {
            assert!(catalog
                .get_platform_role(deployment_system_role_id(product))
                .await
                .unwrap()
                .is_some_and(|role| role.system));
            assert!(catalog
                .get_role(
                    SINGLE_TENANT_ID.to_string(),
                    tenant_system_role_id(SINGLE_TENANT_ID, product),
                )
                .await
                .unwrap()
                .is_some());
        }
    }

    #[tokio::test]
    async fn second_boot_writes_nothing_and_moves_no_timestamp() {
        let catalog = seeded_catalog().await;
        let users = MemoryUserDirectory::new();
        let products = products_of(&[
            ("commerce.suite", "forge.app.mall"),
            ("platform.console", "forge.app.platform"),
        ]);
        boot(TenantMode::Single, &catalog, &users, &products).await;
        // A settled row carries the first boot's stamp; a no-op boot leaves it.
        let mut settled = catalog
            .get_tenant(SINGLE_TENANT_ID.into())
            .await
            .unwrap()
            .unwrap();
        settled.updated_at = 7;
        catalog.save_tenant(settled).await.unwrap();
        let roles_before = catalog.list_all_roles().await.unwrap();

        let written = boot(TenantMode::Single, &catalog, &users, &products).await;

        assert_eq!(written, 0, "an unchanged boot derives no role write");
        assert_eq!(
            catalog
                .get_tenant(SINGLE_TENANT_ID.into())
                .await
                .unwrap()
                .unwrap()
                .updated_at,
            7,
            "an unchanged assignment is not rewritten"
        );
        assert_eq!(catalog.list_all_roles().await.unwrap(), roles_before);
    }

    #[tokio::test]
    async fn multi_boot_derives_roles_without_touching_assignments() {
        let catalog = seeded_catalog().await;
        let users = MemoryUserDirectory::new();
        let products = products_of(&[
            ("commerce.suite", "forge.app.mall"),
            ("platform.console", "forge.app.platform"),
        ]);
        // `t1` already holds one product; `t2` holds none.
        catalog
            .update_tenant_with_products(tenant("t1"), vec!["commerce.suite".into()])
            .await
            .unwrap();

        let written = boot(TenantMode::Multi, &catalog, &users, &products).await;

        assert_eq!(
            written, 3,
            "two deployment roles plus the assigned tenant's role"
        );
        assert!(
            catalog
                .get_tenant(SINGLE_TENANT_ID.into())
                .await
                .unwrap()
                .is_none(),
            "multi mode never creates the reserved tenant"
        );
        assert_eq!(
            catalog.list_tenant_products("t1".into()).await.unwrap(),
            vec!["commerce.suite".to_string()],
            "multi mode leaves operator assignments alone"
        );
        assert!(catalog
            .list_tenant_products("t2".into())
            .await
            .unwrap()
            .is_empty());
        assert!(catalog
            .get_role("t1".into(), tenant_system_role_id("t1", "commerce.suite"))
            .await
            .unwrap()
            .is_some());
        assert!(catalog.list_roles("t2".into()).await.unwrap().is_empty());
        for product in ["commerce.suite", "platform.console"] {
            assert!(catalog
                .get_platform_role(deployment_system_role_id(product))
                .await
                .unwrap()
                .is_some());
        }
    }

    /// A holder of the deployment role is re-materialized from it, so the boot
    /// derivation is what makes a seeded account usable without a product save.
    #[tokio::test]
    async fn single_boot_materializes_a_held_deployment_role() {
        let catalog = seeded_catalog().await;
        let users = MemoryUserDirectory::new();
        let products = products_of(&[("platform.console", "forge.app.platform")]);
        // The holder exists before the role does — the seed accounts' shape.
        users
            .upsert(UserAccount {
                id: "admin".into(),
                username: "admin".into(),
                password: String::new(),
                status: UserStatus::Active,
                permissions: vec![],
                perm_version: 1,
                deleted: false,
                attrs: AttrMap::new(),
                allowed_entries: vec![],
                locale: "zh-CN".into(),
                is_super_admin: false,
            })
            .await
            .unwrap();
        catalog
            .save_membership(UserTenantMembership {
                user_id: "admin".into(),
                scope: RoleScope::Deployment,
                role_ids: vec![deployment_system_role_id("platform.console")],
                ..Default::default()
            })
            .await
            .unwrap();

        boot(TenantMode::Single, &catalog, &users, &products).await;

        let account = users.find_by_id("admin").await.unwrap().expect("account");
        assert!(
            account
                .permissions
                .iter()
                .any(|code| code == "system.users.access"),
            "holder permissions come from the derived role: {:?}",
            account.permissions
        );
    }
}
