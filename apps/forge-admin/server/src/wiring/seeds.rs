//! Product seed runner (ledger-backed) using the sealed ModuleApp Container.

use crate::database::seeders::{product_seed_registry, ProductSeedInput};
use forge_admin_runtime::MenuSeed;
use forge_module_system::{SharedCatalog, SharedHasher, SharedNotifications, SharedUsers};
use forge_data_postgres::PgDatabase;
use forge_kernel::di::Container;
use forge_seed::{context, PgSeedStore, SeedRunner, DEFAULT_SEED_LOCK_KEY};
use std::sync::Arc;

pub async fn run(
    db: &PgDatabase,
    admin_password: String,
    seed_force: bool,
    catalog: SharedCatalog,
    users: SharedUsers,
    hasher: SharedHasher,
    notifications: SharedNotifications,
    menus: Vec<MenuSeed>,
    container: Container,
) -> Result<(), String> {
    let seed_store = PgSeedStore::new(db.clone());
    seed_store
        .ensure_schema()
        .await
        .map_err(|e| format!("seed ledger schema: {e}"))?;
    let registry = product_seed_registry(ProductSeedInput {
        admin_password,
        catalog,
        users,
        hasher,
        notifications,
        menus,
        db: Arc::new(db.clone()),
    })
    .map_err(|e| format!("product seed registry: {e}"))?;
    let runner_ctx = context(container);
    let ledger = Arc::new(seed_store.clone());
    seed_store
        .run_locked(DEFAULT_SEED_LOCK_KEY, async move |_db| {
            SeedRunner::new(registry, ledger, runner_ctx)
                .run_pending(seed_force)
                .await
        })
        .await
        .map_err(|e| format!("run product seeds: {e}"))?;
    Ok(())
}
