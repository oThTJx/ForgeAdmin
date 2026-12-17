use super::*;
use forge_admin_runtime::{ApplicationSurface, ShellIncludes};
use forge_auth::{MemoryUserDirectory, UserAccount, UserStatus};
use forge_kernel::core::{AttrMap, NoopSessionInvalidation, SINGLE_TENANT_ID};
use forge_kernel::module::{ModuleDescriptor, ModuleKind};
use forge_module_system::role_product::{deployment_system_role_id, tenant_system_role_id};
use forge_module_system::{
    MembershipStore, MemoryCatalog, MenuRecord, MenuStore, Product, RoleRecord, RoleScope,
    RoleStore, TenantRecord, TenantStatus, TenantStore, UserTenantMembership,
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

/// The product delete and its role cascade are two writes: a failure between
/// them leaves roles naming a product the catalog no longer has, and the
/// derivation loop (catalog products only) never visits them again. The boot
/// sweep repairs exactly that window — with the delete path's holder
/// semantics — and is idempotent.
#[tokio::test]
async fn boot_sweeps_roles_of_a_catalog_absent_product() {
    let catalog = seeded_catalog().await;
    let users = MemoryUserDirectory::new();
    let products = products_of(&[("platform.console", "forge.app.platform")]);
    boot(TenantMode::Single, &catalog, &users, &products).await;
    for id in ["p1", "u1"] {
        users
            .upsert(UserAccount {
                id: id.into(),
                username: id.into(),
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
    }
    // The crash window: the product row is gone, its roles and their holders
    // are not. One row per domain, both carrying a real menu.
    let orphan = "gone.product";
    let deployment = RoleRecord {
        id: deployment_system_role_id(orphan),
        scope: RoleScope::Deployment,
        name: "已删管理员".into(),
        product_id: Some(orphan.into()),
        system: true,
        menu_ids: vec!["system.users".into()],
        ..Default::default()
    };
    let tenant = RoleRecord {
        id: tenant_system_role_id(SINGLE_TENANT_ID, orphan),
        scope: RoleScope::Tenant,
        tenant_id: Some(SINGLE_TENANT_ID.into()),
        name: "已删租户管理员".into(),
        product_id: Some(orphan.into()),
        system: true,
        menu_ids: vec!["system.users".into()],
        ..Default::default()
    };
    // A role of a **known** product (and a product-less one) must survive.
    let known = RoleRecord {
        id: "console-ops".into(),
        scope: RoleScope::Deployment,
        name: "平台运营".into(),
        product_id: Some("platform.console".into()),
        ..Default::default()
    };
    for role in [deployment.clone(), tenant.clone(), known] {
        catalog.save_role(role).await.unwrap();
    }
    catalog
        .save_membership(UserTenantMembership {
            user_id: "p1".into(),
            scope: RoleScope::Deployment,
            role_ids: vec![deployment.id.clone()],
            ..Default::default()
        })
        .await
        .unwrap();
    catalog
        .save_membership(forge_module_system::active_membership(
            "u1",
            SINGLE_TENANT_ID,
            vec![tenant.id.clone()],
            None,
        ))
        .await
        .unwrap();
    // Materialize the holders so the sweep has grants to withdraw.
    let inv = NoopSessionInvalidation;
    forge_module_system::authz_sync::resync_platform_role_holders(
        &catalog, &users, &inv, &deployment.id,
    )
    .await
    .unwrap();
    forge_module_system::authz_sync::resync_role_holders(
        &catalog,
        &users,
        &inv,
        SINGLE_TENANT_ID,
        &tenant.id,
    )
    .await
    .unwrap();
    for id in ["p1", "u1"] {
        assert!(
            users
                .find_by_id(id)
                .await
                .unwrap()
                .unwrap()
                .permissions
                .iter()
                .any(|code| code == "system.users.access"),
            "fixture: {id} holds the orphan role's grants"
        );
    }

    let written = boot(TenantMode::Single, &catalog, &users, &products).await;

    assert_eq!(written, 0, "the catalog itself re-derives nothing new");
    let roles = catalog.list_all_roles().await.unwrap();
    assert!(
        !roles
            .iter()
            .any(|role| role.product_id.as_deref() == Some(orphan)),
        "both domains' orphan roles are gone: {roles:?}"
    );
    assert!(
        roles
            .iter()
            .any(|role| role.id == "console-ops"),
        "a role of a known product survives"
    );
    let platform = catalog
        .get_platform_membership("p1".into())
        .await
        .unwrap()
        .expect("membership");
    assert!(
        platform.role_ids.iter().all(|id| id != &deployment.id),
        "the deployment holder is stripped: {:?}",
        platform.role_ids
    );
    let membership = catalog
        .get_membership("u1".into(), SINGLE_TENANT_ID.into())
        .await
        .unwrap()
        .expect("membership");
    assert!(
        membership.role_ids.iter().all(|id| id != &tenant.id),
        "the tenant holder is stripped: {:?}",
        membership.role_ids
    );
    for id in ["p1", "u1"] {
        assert!(
            users
                .find_by_id(id)
                .await
                .unwrap()
                .unwrap()
                .permissions
                .is_empty(),
            "{id} keeps no grant of the swept role"
        );
    }

    // Idempotent: a second sweep finds no orphan and writes nothing.
    let before = catalog.list_all_roles().await.unwrap();
    boot(TenantMode::Single, &catalog, &users, &products).await;
    assert_eq!(catalog.list_all_roles().await.unwrap(), before);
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
