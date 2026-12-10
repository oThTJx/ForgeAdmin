//! Product named seeders assembled for host startup.

mod admin;
mod menus;
mod rbac_v2;
mod samples;

use forge_admin_runtime::MenuSeed;
use forge_auth::{PasswordHasher, UserDirectory};
use forge_data::Executor;
use forge_module_messaging::InboxStore;
use forge_module_system::{CatalogStore, SharedCatalog};
use forge_seed::{SeedError, SeedRegistry};
use std::sync::Arc;

pub use admin::AdminSeeder;
pub use menus::MenusSeeder;
pub use rbac_v2::RbacV2Seeder;
pub use samples::{CrmSampleSeeder, OrdersSampleSeeder, TenantHostSampleSeeder};

/// Inputs required to build the product seeder registry.
pub struct ProductSeedInput {
    pub admin_password: String,
    pub catalog: SharedCatalog,
    pub users: Arc<dyn UserDirectory>,
    pub hasher: Arc<dyn PasswordHasher>,
    pub inbox: Option<Arc<dyn InboxStore>>,
    pub menus: Vec<MenuSeed>,
    pub active_owner_ids: Vec<String>,
    pub db: Arc<dyn Executor>,
    /// When false (default), skip orders/CRM demo sample seeders.
    pub seed_samples: bool,
}

/// Stable product seed registry shared by `app` and integration tests.
pub fn product_seed_registry(input: ProductSeedInput) -> Result<SeedRegistry, SeedError> {
    let mut registry = SeedRegistry::new();
    registry.register(Arc::new(MenusSeeder {
        catalog: input.catalog.clone(),
        menus: input.menus,
        active_owner_ids: input.active_owner_ids,
    }))?;
    registry.register(Arc::new(RbacV2Seeder {
        catalog: input.catalog.clone(),
    }))?;
    let seed_samples = input.seed_samples;
    let sample_password = input.admin_password.clone();
    let sample_users = input.users.clone();
    let sample_catalog = input.catalog.clone();
    let sample_hasher = input.hasher.clone();
    registry.register(Arc::new(AdminSeeder {
        password: input.admin_password,
        users: input.users,
        catalog: input.catalog,
        hasher: input.hasher,
        inbox: input.inbox,
    }))?;
    if seed_samples {
        registry.register(Arc::new(TenantHostSampleSeeder {
            password: sample_password,
            users: sample_users,
            catalog: sample_catalog,
            hasher: sample_hasher,
        }))?;
        #[cfg(feature = "orders")]
        registry.register(Arc::new(OrdersSampleSeeder {
            db: input.db.clone(),
        }))?;
        #[cfg(feature = "crm")]
        registry.register(Arc::new(CrmSampleSeeder { db: input.db }))?;
        #[cfg(not(any(feature = "orders", feature = "crm")))]
        let _ = input.db;
    } else {
        let _ = input.db;
    }
    Ok(registry)
}

/// Trait objects used by seeders (re-export convenience).
pub type DynCatalog = dyn CatalogStore;
