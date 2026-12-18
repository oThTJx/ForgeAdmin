use super::*;
use forge_admin_runtime::{ApplicationSurface, ShellIncludes};
use forge_auth::MemoryUserDirectory;
use forge_kernel::core::{NoopSessionInvalidation, SINGLE_TENANT_ID};
use forge_kernel::module::{ModuleDescriptor, ModuleKind};
use forge_module_system::{MemoryCatalog, Product, RoleStore, TenantStore};
use std::collections::BTreeMap;

fn apps() -> AppCatalog {
    let descriptors = vec![
        ModuleDescriptor::new("forge.module.system").module_kind(ModuleKind::Platform),
        ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App),
    ];
    let surface = |owner: &str, home: &str| {
        (
            owner.to_string(),
            ApplicationSurface {
                title: owner.into(),
                title_i18n: BTreeMap::new(),
                icon: None,
                sort: 1,
                home_path: home.into(),
                includes: ShellIncludes::default(),
            },
        )
    };
    let surfaces = vec![
        surface("forge.module.system", "/"),
        surface("forge.module.mall", "/biz/mall"),
    ];
    AppCatalog::build(&descriptors, &surfaces).expect("apps")
}

fn products() -> ProductCatalog {
    ProductCatalog::build(
        vec![Product {
            id: "commerce.suite".into(),
            title: "Commerce".into(),
            apps: vec!["forge.app.mall".into()],
            ..Default::default()
        }],
        &apps(),
    )
    .expect("products")
}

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
async fn single_boot_entitles_default_tenant_and_ensures_owner_role() {
    let catalog = MemoryCatalog::new();
    let users = MemoryUserDirectory::new();
    let products = products();

    let written = boot(TenantMode::Single, &catalog, &users, &products).await;

    assert_eq!(written, 1);
    let reserved = catalog
        .get_tenant(SINGLE_TENANT_ID.into())
        .await
        .unwrap()
        .expect("reserved tenant");
    assert_eq!(reserved.status, forge_module_system::TenantStatus::Active);
    assert_eq!(
        catalog
            .list_tenant_products(SINGLE_TENANT_ID.into())
            .await
            .unwrap(),
        vec!["commerce.suite".to_string()]
    );
    assert!(catalog
        .get_role(
            SINGLE_TENANT_ID.to_string(),
            forge_module_system::owner_role_id(SINGLE_TENANT_ID)
        )
        .await
        .unwrap()
        .is_some());
}

#[tokio::test]
async fn second_boot_is_a_no_op() {
    let catalog = MemoryCatalog::new();
    let users = MemoryUserDirectory::new();
    let products = products();
    boot(TenantMode::Single, &catalog, &users, &products).await;
    let mut settled = catalog
        .get_tenant(SINGLE_TENANT_ID.into())
        .await
        .unwrap()
        .unwrap();
    settled.updated_at = 7;
    catalog.save_tenant(settled).await.unwrap();

    let written = boot(TenantMode::Single, &catalog, &users, &products).await;

    assert_eq!(written, 0);
    assert_eq!(
        catalog
            .get_tenant(SINGLE_TENANT_ID.into())
            .await
            .unwrap()
            .unwrap()
            .updated_at,
        7
    );
}
