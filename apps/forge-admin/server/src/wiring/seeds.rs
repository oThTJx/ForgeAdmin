//! Product seed runner (ledger-backed) using the sealed ModuleApp Container.

use crate::database::seeders::{product_seed_registry, ProductSeedInput};
use forge_admin_runtime::MenuSeed;
use forge_data_postgres::PgDatabase;
use forge_kernel::di::Container;
use forge_module_messaging::InboxStore;
use forge_module_system::{SharedCatalog, SharedHasher, SharedUsers};
use forge_seed::{context, PgSeedStore, SeedRunner, DEFAULT_SEED_LOCK_KEY};
use std::sync::Arc;

pub(crate) struct SeedRunInput<'a> {
    pub db: &'a PgDatabase,
    pub admin_password: String,
    pub seed_force: bool,
    pub seed_samples: bool,
    pub catalog: SharedCatalog,
    pub users: SharedUsers,
    pub hasher: SharedHasher,
    pub inbox: Option<Arc<dyn InboxStore>>,
    pub menus: Vec<MenuSeed>,
    pub container: Container,
}

pub(crate) async fn run(input: SeedRunInput<'_>) -> Result<(), String> {
    let SeedRunInput {
        db,
        admin_password,
        seed_force,
        seed_samples,
        catalog,
        users,
        hasher,
        inbox,
        menus,
        container,
    } = input;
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
        inbox,
        menus,
        db: Arc::new(db.clone()),
        seed_samples,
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
