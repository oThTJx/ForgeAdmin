//! Product seeder startup. Soft-skips without `FORGE_DATABASE_URL`.

mod support;

use forge_admin_server::config::AppConfig;
use forge_admin_server::host::{self, HostBuildInput};
use forge_admin_server::database::migrations;
use forge_data_postgres::PgDatabase;
use forge_seed::{PgSeedStore, SeedLedger};

async fn open_db() -> Option<(String, PgDatabase)> {
    let Ok(url) = std::env::var("FORGE_DATABASE_URL") else {
        eprintln!("FORGE_DATABASE_URL unset -- explicit Postgres skip");
        return None;
    };
    if url.trim().is_empty() {
        eprintln!("FORGE_DATABASE_URL empty -- explicit Postgres skip");
        return None;
    }
    let db = PgDatabase::connect(&url).await.expect("connect");
    migrations::run(&db).await.expect("migrations");
    Some((url, db))
}

fn test_config(database_url: &str, run_seeds: bool) -> AppConfig {
    let mut cfg = AppConfig::for_test(database_url);
    cfg.run_seeds = run_seeds;
    cfg.seed_force = false;
    cfg
}

#[tokio::test]
async fn startup_twice_is_idempotent() {
    let Some((url, db)) = open_db().await else {
        return;
    };
    let store = PgSeedStore::new(db.clone());
    store.ensure_schema().await.expect("schema");

    let _ = host::build(HostBuildInput {
        config: test_config(&url, true),
        database: db.clone(),
    })
    .await
    .expect("first build");
    let _ = host::build(HostBuildInput {
        config: test_config(&url, true),
        database: db.clone(),
    })
    .await
    .expect("second build");

    for id in [
        "forge.host.admin",
        "forge.module.system.menus",
        #[cfg(feature = "orders")]
        "forge.extension.orders.sample",
        #[cfg(feature = "crm")]
        "forge.extension.crm.sample",
    ] {
        let row = store.get(id).await.expect("ledger get");
        assert!(row.is_some(), "missing ledger row for {id}");
    }
}

#[tokio::test]
async fn disabled_seeding_writes_nothing() {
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
        config: test_config(&url, false),
        database: db,
    })
    .await
    .expect("build with seeds disabled");

    assert!(store.get("forge.host.admin").await.unwrap().is_none());
}
