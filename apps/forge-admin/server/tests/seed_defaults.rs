//! Sample seeders are opt-in (`FORGE_SEED_SAMPLES` default off).

use forge_admin_server::database::seeders::{product_seed_registry, ProductSeedInput};
use forge_auth::{default_hasher, MemoryUserDirectory};
use forge_data::{Executor, MemoryDatabase};
use forge_module_system::MemoryCatalog;
use std::sync::Arc;

fn input(seed_samples: bool) -> ProductSeedInput {
    let db: Arc<dyn Executor> = Arc::new(MemoryDatabase::new());
    ProductSeedInput {
        admin_password: "test-password-ok".into(),
        catalog: Arc::new(MemoryCatalog::new()),
        users: Arc::new(MemoryUserDirectory::new()),
        hasher: default_hasher(),
        inbox: None,
        menus: Vec::new(),
        active_owner_ids: Vec::new(),
        db,
        seed_samples,
    }
}

#[test]
fn sample_seeders_absent_by_default() {
    let registry = product_seed_registry(input(false)).expect("registry");
    #[cfg(feature = "orders")]
    assert!(
        registry.get("forge.module.orders.sample").is_none(),
        "orders sample must require FORGE_SEED_SAMPLES=1"
    );
    #[cfg(feature = "crm")]
    assert!(
        registry.get("forge.module.crm.sample").is_none(),
        "crm sample must require FORGE_SEED_SAMPLES=1"
    );
    assert!(registry.get("forge.host.admin").is_some());
    assert!(registry.get("forge.module.system.menus").is_some());
}

#[test]
fn sample_seeders_registered_when_opted_in() {
    let registry = product_seed_registry(input(true)).expect("registry");
    #[cfg(feature = "orders")]
    assert!(registry.get("forge.module.orders.sample").is_some());
    #[cfg(feature = "crm")]
    assert!(registry.get("forge.module.crm.sample").is_some());
}

#[test]
fn tenant_name_seeder_registered() {
    let registry = product_seed_registry(input(false)).expect("registry");
    assert!(registry.get("forge.host.tenant-names").is_some());
}

#[tokio::test]
async fn tenant_name_seeder_repairs_placeholder_default_name() {
    use forge_admin_server::database::seeders::TenantDefaultNameSeeder;
    use forge_module_system::{TenantRecord, TenantStatus};
    use forge_seed::Seeder;

    let catalog = Arc::new(MemoryCatalog::new());
    catalog
        .save_tenant(TenantRecord {
            id: "default".into(),
            name: "default".into(),
            status: TenantStatus::Active,
            description: None,
            created_at: 0,
            updated_at: 0,
        })
        .await
        .expect("seed placeholder tenant");

    TenantDefaultNameSeeder {
        catalog: catalog.clone(),
    }
    .run(&forge_seed::context())
    .await
    .expect("run seeder");

    let tenant = catalog
        .get_tenant("default".into())
        .await
        .expect("get tenant")
        .expect("tenant row");
    assert_eq!(tenant.name, "Default");
}

use forge_module_system::*;
