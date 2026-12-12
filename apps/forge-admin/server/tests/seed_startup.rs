//! Product seeder startup. Soft-skips without `FORGE_DATABASE_URL`.

mod support;

use forge_admin_server::config::AppConfig;
use forge_admin_server::database::migrations;
use forge_admin_server::host::{self, HostBuildInput};
use forge_data_postgres::PgDatabase;
use forge_seed::{PgSeedStore, SeedLedger};

static SEED_DB_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn open_db() -> Option<(String, PgDatabase)> {
    let Some(url) = support::database_url_from_env() else {
        eprintln!("FORGE_DATABASE_URL unset -- explicit Postgres skip");
        return None;
    };
    let db = PgDatabase::connect(&url).await.expect("connect");
    migrations::run(&db).await.expect("migrations");
    Some((url, db))
}

fn test_config(database_url: &str, run_seeds: bool, seed_samples: bool) -> AppConfig {
    let mut cfg = support::test_config(database_url);
    cfg.run_seeds = run_seeds;
    cfg.seed_samples = seed_samples;
    cfg.seed_force = false;
    cfg
}

#[tokio::test]
async fn startup_twice_is_idempotent() {
    let _db_guard = SEED_DB_LOCK.lock().await;
    let Some((url, db)) = open_db().await else {
        return;
    };
    let store = PgSeedStore::new(db.clone());
    store.ensure_schema().await.expect("schema");

    let _ = host::build(HostBuildInput {
        config: test_config(&url, true, true),
        database: db.clone(),
        profile: support::admin_profile(),
    })
    .await
    .expect("first build");
    let _ = host::build(HostBuildInput {
        config: test_config(&url, true, true),
        database: db.clone(),
        profile: support::admin_profile(),
    })
    .await
    .expect("second build");

    for id in [
        "forge.host.admin",
        "forge.module.system.menus",
        #[cfg(feature = "orders")]
        "forge.module.orders.sample",
        #[cfg(feature = "crm")]
        "forge.module.crm.sample",
    ] {
        let row = store.get(id).await.expect("ledger get");
        assert!(row.is_some(), "missing ledger row for {id}");
    }
}

#[tokio::test]
async fn disabled_seeding_writes_nothing() {
    let _db_guard = SEED_DB_LOCK.lock().await;
    let Some((url, db)) = open_db().await else {
        return;
    };
    let store = PgSeedStore::new(db.clone());
    store.ensure_schema().await.expect("schema");
    store
        .delete("forge.host.admin")
        .await
        .expect("clear admin ledger");

    let _ = host::build(HostBuildInput {
        config: test_config(&url, false, false),
        database: db,
        profile: support::admin_profile(),
    })
    .await
    .expect("build with seeds disabled");

    assert!(store.get("forge.host.admin").await.unwrap().is_none());
}

#[tokio::test]
async fn samples_opt_in_default_off() {
    let _db_guard = SEED_DB_LOCK.lock().await;
    let Some((url, db)) = open_db().await else {
        return;
    };
    let store = PgSeedStore::new(db.clone());
    store.ensure_schema().await.expect("schema");
    for id in [
        #[cfg(feature = "orders")]
        "forge.module.orders.sample",
        #[cfg(feature = "crm")]
        "forge.module.crm.sample",
    ] {
        let _ = store.delete(id).await;
    }

    let _ = host::build(HostBuildInput {
        config: test_config(&url, true, false),
        database: db,
        profile: support::admin_profile(),
    })
    .await
    .expect("build without sample seeds");

    #[cfg(feature = "orders")]
    assert!(
        store
            .get("forge.module.orders.sample")
            .await
            .unwrap()
            .is_none(),
        "orders sample must stay off without FORGE_SEED_SAMPLES"
    );
    #[cfg(feature = "crm")]
    assert!(
        store
            .get("forge.module.crm.sample")
            .await
            .unwrap()
            .is_none(),
        "crm sample must stay off without FORGE_SEED_SAMPLES"
    );
}
