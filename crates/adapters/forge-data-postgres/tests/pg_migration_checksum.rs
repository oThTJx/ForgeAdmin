//! Ignored by default. Run with:
//! `FORGE_DATABASE_URL=postgres://... cargo test -p forge-data-postgres --test pg_migration_checksum -- --ignored`

use forge_data::{DataError, Migration, MigrationStore, Migrator};
use forge_data_postgres::{PgDatabase, PgMigrationStore, PgPluginMigrationStore};

fn database_url() -> Option<String> {
    std::env::var("FORGE_DATABASE_URL")
        .ok()
        .filter(|s| !s.is_empty())
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn postgres_rejects_changed_applied_checksum() {
    let url = database_url().expect("FORGE_DATABASE_URL");
    let db = PgDatabase::connect(&url).await.expect("connect");
    let store = PgMigrationStore::new(db.clone());

    store.ensure_table().await.unwrap();
    sqlx::query("DELETE FROM forge_migrations WHERE version >= 9200 AND version < 9300")
        .execute(db.pool())
        .await
        .unwrap();

    let original = Migrator::new(vec![Migration::new(
        9201,
        "checksum_smoke",
        "SELECT 1",
    )])
    .unwrap();
    original.up(&store).await.unwrap();
    original.check(&store).await.unwrap();

    let changed = Migrator::new(vec![Migration::new(
        9201,
        "checksum_smoke",
        "SELECT 2",
    )])
    .unwrap();
    let err = changed.check(&store).await.expect_err("checksum mismatch");
    assert!(
        matches!(err, DataError::ChecksumMismatch { version: 9201 }),
        "{err:?}"
    );

    sqlx::query("DELETE FROM forge_migrations WHERE version = 9201")
        .execute(db.pool())
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn plugin_ledger_is_independent_of_host_table() {
    let url = database_url().expect("FORGE_DATABASE_URL");
    let db = PgDatabase::connect(&url).await.expect("connect");
    let host = PgMigrationStore::new(db.clone());
    let plugin = PgPluginMigrationStore::new(db.clone(), "forge.plugin.orders");

    host.ensure_table().await.unwrap();
    plugin.ensure_table().await.unwrap();
    sqlx::query("DELETE FROM forge_migrations WHERE version = 9210")
        .execute(db.pool())
        .await
        .unwrap();
    sqlx::query(
        "DELETE FROM forge_plugin_migrations WHERE plugin_id = $1 AND version = 9210",
    )
    .bind("forge.plugin.orders")
    .execute(db.pool())
    .await
    .unwrap();

    let host_mig = Migrator::new(vec![Migration::new(9210, "host", "SELECT 1")]).unwrap();
    let plugin_mig = Migrator::new(vec![Migration::new(9210, "plugin", "SELECT 1")]).unwrap();
    host_mig.up(&host).await.unwrap();
    plugin_mig.up(&plugin).await.unwrap();

    assert_eq!(host.applied_versions().await.unwrap(), vec![9210]);
    assert_eq!(plugin.applied_versions().await.unwrap(), vec![9210]);

    sqlx::query("DELETE FROM forge_migrations WHERE version = 9210")
        .execute(db.pool())
        .await
        .unwrap();
    sqlx::query(
        "DELETE FROM forge_plugin_migrations WHERE plugin_id = $1 AND version = 9210",
    )
    .bind("forge.plugin.orders")
    .execute(db.pool())
    .await
    .unwrap();
}
