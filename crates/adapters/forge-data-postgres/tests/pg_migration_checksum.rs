//! Ignored by default. Run with:
//! `FORGE_DATABASE_URL=postgres://... cargo test -p forge-data-postgres --test pg_migration_checksum -- --ignored`

use forge_data::{DataError, Migration, MigrationOwner, MigrationStore, Migrator};
use forge_data_postgres::{PgDatabase, PgMigrationStore};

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
    sqlx::query(
        "DELETE FROM forge_schema_migrations
         WHERE owner_kind = 'host' AND owner_id = 'forge.host.forge-admin'
           AND version >= 9200 AND version < 9300",
    )
    .execute(db.pool())
    .await
    .unwrap();

    let original = Migrator::new(vec![Migration::new(9201, "checksum_smoke", "SELECT 1")]).unwrap();
    original.up(&store).await.unwrap();
    original.check(&store).await.unwrap();

    let changed = Migrator::new(vec![Migration::new(9201, "checksum_smoke", "SELECT 2")]).unwrap();
    let err = changed.check(&store).await.expect_err("checksum mismatch");
    assert!(
        matches!(err, DataError::ChecksumMismatch { version: 9201 }),
        "{err:?}"
    );

    sqlx::query(
        "DELETE FROM forge_schema_migrations
         WHERE owner_kind = 'host' AND owner_id = 'forge.host.forge-admin' AND version = 9201",
    )
    .execute(db.pool())
    .await
    .unwrap();
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn owned_ledgers_are_independent_under_canonical_table() {
    let url = database_url().expect("FORGE_DATABASE_URL");
    let db = PgDatabase::connect(&url).await.expect("connect");
    let host = PgMigrationStore::new(db.clone());
    let extension = PgMigrationStore::for_owner(
        db.clone(),
        MigrationOwner::extension("forge.extension.orders"),
    );

    host.ensure_table().await.unwrap();
    extension.ensure_table().await.unwrap();
    // Isolate from other ignored suites that may leave host/extension rows.
    sqlx::query(
        "DELETE FROM forge_schema_migrations
         WHERE (owner_kind = 'host' AND owner_id = 'forge.host.forge-admin')
            OR (owner_kind = 'extension' AND owner_id = 'forge.extension.orders')",
    )
    .execute(db.pool())
    .await
    .unwrap();

    let host_mig = Migrator::new(vec![Migration::new(9210, "host", "SELECT 1")]).unwrap();
    let ext_mig = Migrator::new(vec![Migration::new(9210, "ext", "SELECT 1")]).unwrap();
    host_mig.up(&host).await.unwrap();
    ext_mig.up(&extension).await.unwrap();

    assert_eq!(host.applied_versions().await.unwrap(), vec![9210]);
    assert_eq!(extension.applied_versions().await.unwrap(), vec![9210]);

    sqlx::query(
        "DELETE FROM forge_schema_migrations
         WHERE version = 9210
           AND (
             (owner_kind = 'host' AND owner_id = 'forge.host.forge-admin')
             OR (owner_kind = 'extension' AND owner_id = 'forge.extension.orders')
           )",
    )
    .execute(db.pool())
    .await
    .unwrap();
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn pre_cutover_fixture_converts_to_canonical_ledger() {
    let url = database_url().expect("FORGE_DATABASE_URL");
    let db = PgDatabase::connect(&url).await.expect("connect");

    // Reset any prior cutover state for this smoke test.
    sqlx::query("DROP TABLE IF EXISTS forge_schema_migration_attempts")
        .execute(db.pool())
        .await
        .ok();
    sqlx::query("DROP TABLE IF EXISTS forge_schema_migrations")
        .execute(db.pool())
        .await
        .ok();
    sqlx::query("DROP TABLE IF EXISTS forge_migrations")
        .execute(db.pool())
        .await
        .ok();
    sqlx::query("DROP TABLE IF EXISTS forge_plugin_migrations")
        .execute(db.pool())
        .await
        .ok();

    let fixture = include_str!("fixtures/pre-cutover-ledgers.sql");
    sqlx::raw_sql(fixture)
        .execute(db.pool())
        .await
        .expect("load fixture");

    let store = PgMigrationStore::new(db.clone());
    store.ensure_table().await.expect("cutover");

    let host_versions = store.applied_versions().await.unwrap();
    assert_eq!(host_versions, vec![1, 2]);

    let system =
        PgMigrationStore::for_owner(db.clone(), MigrationOwner::module("forge.module.system"));
    assert_eq!(system.applied_versions().await.unwrap(), vec![1]);

    let orders = PgMigrationStore::for_owner(
        db.clone(),
        MigrationOwner::extension("forge.extension.orders"),
    );
    assert_eq!(orders.applied_versions().await.unwrap(), vec![100]);

    let legacy_host: (bool,) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'forge_migrations')",
    )
    .fetch_one(db.pool())
    .await
    .unwrap();
    assert!(!legacy_host.0, "legacy host ledger must be dropped");

    let legacy_plugin: (bool,) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_name = 'forge_plugin_migrations')",
    )
    .fetch_one(db.pool())
    .await
    .unwrap();
    assert!(!legacy_plugin.0, "legacy plugin ledger must be dropped");
}
