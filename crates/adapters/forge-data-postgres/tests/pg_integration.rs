//! Ignored by default. Run with:
//! `FORGE_DATABASE_URL=postgres://... cargo test -p forge-data-postgres -- --ignored`

use forge_data::{Executor, Migration, MigrationStore, Migrator, Statement, Transaction, Value};
use forge_data_postgres::{PgDatabase, PgMigrationStore};

fn database_url() -> Option<String> {
    std::env::var("FORGE_DATABASE_URL")
        .ok()
        .filter(|s| !s.is_empty())
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn postgres_executor_insert_select_and_tx_rollback() {
    let url = database_url().expect("FORGE_DATABASE_URL");
    let db = PgDatabase::connect(&url).await.expect("connect");

    db.execute(Statement::new(
        "DROP TABLE IF EXISTS forge_pg_smoke",
        vec![],
    ))
    .await
    .unwrap();
    db.execute(Statement::new(
        "CREATE TABLE forge_pg_smoke (id TEXT PRIMARY KEY, name TEXT NOT NULL)",
        vec![],
    ))
    .await
    .unwrap();

    db.execute(Statement::new(
        "INSERT INTO forge_pg_smoke (id, name) VALUES ($1, $2)",
        vec![Value::String("u1".into()), Value::String("ada".into())],
    ))
    .await
    .unwrap();

    let row = db
        .fetch_one(Statement::new(
            "SELECT id, name FROM forge_pg_smoke WHERE id = $1",
            vec![Value::String("u1".into())],
        ))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.get("name"), Some(&Value::String("ada".into())));

    let mut tx = db.begin().await.unwrap();
    tx.execute(Statement::new(
        "INSERT INTO forge_pg_smoke (id, name) VALUES ($1, $2)",
        vec![Value::String("u2".into()), Value::String("temp".into())],
    ))
    .await
    .unwrap();
    tx.rollback().await.unwrap();

    let missing = db
        .fetch_one(Statement::new(
            "SELECT id FROM forge_pg_smoke WHERE id = $1",
            vec![Value::String("u2".into())],
        ))
        .await
        .unwrap();
    assert!(missing.is_none());

    db.execute(Statement::new("DROP TABLE forge_pg_smoke", vec![]))
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn postgres_migrator_applies_once() {
    let url = database_url().expect("FORGE_DATABASE_URL");
    let db = PgDatabase::connect(&url).await.expect("connect");
    let store = PgMigrationStore::new(db.clone());

    store.ensure_table().await.unwrap();
    db.execute(Statement::new(
        "DROP TABLE IF EXISTS forge_pg_mig_items",
        vec![],
    ))
    .await
    .unwrap();
    db.execute(Statement::new(
        "DELETE FROM forge_schema_migrations
         WHERE owner_kind = 'host' AND owner_id = 'forge.host.forge-admin'
           AND version >= 9000 AND version < 9100",
        vec![],
    ))
    .await
    .unwrap();
    let migrator = Migrator::new(vec![Migration::new(
        9001,
        "create_items",
        "CREATE TABLE IF NOT EXISTS forge_pg_mig_items (id TEXT PRIMARY KEY)",
    )])
    .unwrap();

    let first = migrator.up(&store).await.unwrap();
    assert_eq!(first, vec![9001]);
    let second = migrator.up(&store).await.unwrap();
    assert!(second.is_empty());

    db.execute(Statement::new(
        "DROP TABLE IF EXISTS forge_pg_mig_items",
        vec![],
    ))
    .await
    .unwrap();
    db.execute(Statement::new(
        "DELETE FROM forge_schema_migrations
         WHERE owner_kind = 'host' AND owner_id = 'forge.host.forge-admin'
           AND version = 9001",
        vec![],
    ))
    .await
    .unwrap();
}
