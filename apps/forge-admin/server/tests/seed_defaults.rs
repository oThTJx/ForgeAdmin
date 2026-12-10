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
    assert!(registry.get("forge.module.system.rbac_v2").is_some());
}

#[test]
fn sample_seeders_registered_when_opted_in() {
    let registry = product_seed_registry(input(true)).expect("registry");
    #[cfg(feature = "orders")]
    assert!(registry.get("forge.module.orders.sample").is_some());
    #[cfg(feature = "crm")]
    assert!(registry.get("forge.module.crm.sample").is_some());
}
