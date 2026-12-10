//! Product seed runner (ledger-backed).

use crate::database::seeders::{product_seed_registry, ProductSeedInput};
use forge_admin_runtime::MenuSeed;
use forge_data_postgres::PgDatabase;
use forge_module_messaging::InboxStore;
use forge_module_system::{SharedCatalog, SharedHasher, SharedInvalidation, SharedUsers};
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
    /// Session store used to revoke sessions of re-materialized accounts.
    pub invalidation: SharedInvalidation,
    pub inbox: Option<Arc<dyn InboxStore>>,
    pub menus: Vec<MenuSeed>,
    pub active_owner_ids: Vec<String>,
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
        invalidation,
        inbox,
        menus,
        active_owner_ids,
    } = input;
    let seed_store = PgSeedStore::new(db.clone());
    seed_store
        .ensure_schema()
        .await
        .map_err(|e| format!("seed ledger schema: {e}"))?;
    let registry = product_seed_registry(ProductSeedInput {
        admin_password,
        catalog: catalog.clone(),
        users: users.clone(),
        hasher,
        inbox,
        menus,
        active_owner_ids,
        db: Arc::new(db.clone()),
        seed_samples,
    })
    .map_err(|e| format!("product seed registry: {e}"))?;
    let runner_ctx = context();
    let ledger = Arc::new(seed_store.clone());
    seed_store
        .run_locked(DEFAULT_SEED_LOCK_KEY, async move |_db| {
            SeedRunner::new(registry, ledger, runner_ctx)
                .run_pending(seed_force)
                .await
        })
        .await
        .map_err(|e| format!("run product seeds: {e}"))?;
    // RBAC v2 user backfill: re-materialize every account's permission codes and
    // data-scope attrs from its roles (the first upgrade revokes sessions once).
    // Running it on every boot is idempotent — only accounts that actually
    // differ are written.
    forge_module_system::authz_sync::resync_all_users(
        catalog.as_ref(),
        users.as_ref(),
        invalidation.as_ref(),
    )
    .await
    .map_err(|e| format!("rbac user backfill: {e}"))?;
    Ok(())
}
