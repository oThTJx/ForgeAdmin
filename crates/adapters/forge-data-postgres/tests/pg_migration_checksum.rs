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
         WHERE owner_kind = 'host' AND owner_id = 'forge.host'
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
         WHERE owner_kind = 'host' AND owner_id = 'forge.host' AND version = 9201",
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
    let mall =
        PgMigrationStore::for_owner(db.clone(), MigrationOwner::module("forge.module.mall"));

    host.ensure_table().await.unwrap();
    mall.ensure_table().await.unwrap();
    sqlx::query(
        "DELETE FROM forge_schema_migrations
         WHERE (owner_kind = 'host' AND owner_id = 'forge.host')
            OR (owner_kind = 'module' AND owner_id = 'forge.module.mall')",
    )
    .execute(db.pool())
    .await
    .unwrap();

    let host_mig = Migrator::new(vec![Migration::new(9210, "host", "SELECT 1")]).unwrap();
    let mall_mig = Migrator::new(vec![Migration::new(9210, "mall", "SELECT 1")]).unwrap();
    host_mig.up(&host).await.unwrap();
    mall_mig.up(&mall).await.unwrap();

    assert_eq!(host.applied_versions().await.unwrap(), vec![9210]);
    assert_eq!(mall.applied_versions().await.unwrap(), vec![9210]);

    sqlx::query(
        "DELETE FROM forge_schema_migrations
         WHERE version = 9210
           AND (
             (owner_kind = 'host' AND owner_id = 'forge.host')
             OR (owner_kind = 'module' AND owner_id = 'forge.module.mall')
           )",
    )
    .execute(db.pool())
    .await
    .unwrap();
}
