#![cfg(feature = "postgres")]

use std::sync::Arc;

use forge_data_postgres::PgDatabase;
use forge_module_integrations::PgPlatformSecretStore;
use forge_secret::envelope::KeyRing;
use forge_secret::{EnvelopeSecretStore, SecretRef, SecretStore, SecretString};

/// Both tests truncate the same table, so serialize them.
static TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn fresh_store() -> Option<(PgDatabase, PgPlatformSecretStore)> {
    let Ok(database_url) = std::env::var("FORGE_TEST_DATABASE_URL") else {
        return None;
    };
    let db = PgDatabase::connect(&database_url).await.unwrap();
    // Mirrors the `forge_platform_secrets` table in the integrations baseline.
    sqlx::raw_sql(sqlx::AssertSqlSafe(
        "CREATE TABLE IF NOT EXISTS forge_platform_secrets (
            path text NOT NULL PRIMARY KEY,
            ciphertext bytea NOT NULL,
            version integer DEFAULT 1 NOT NULL,
            updated_at timestamp with time zone DEFAULT now() NOT NULL
        )",
    ))
    .execute(db.pool())
    .await
    .unwrap();
    sqlx::raw_sql("TRUNCATE forge_platform_secrets")
        .execute(db.pool())
        .await
        .unwrap();
    let store = PgPlatformSecretStore::new(db.clone());
    Some((db, store))
}

#[tokio::test]
async fn sealed_values_survive_a_new_store_instance() {
    let _guard = TEST_LOCK.lock().await;
    let Some((db, first)) = fresh_store().await else {
        return;
    };
    let reference = SecretRef::vault("ai/credential/persisted");
    let sealed = EnvelopeSecretStore::new(Arc::new(first), KeyRing::new(1, [5u8; 32]));
    sealed
        .put(&reference, SecretString::new("sk-persisted-secret"))
        .await
        .unwrap();

    // A row exists and contains no plaintext.
    let row: (Vec<u8>,) =
        sqlx::query_as("SELECT ciphertext FROM forge_platform_secrets WHERE path = $1")
            .bind("ai/credential/persisted")
            .fetch_one(db.pool())
            .await
            .unwrap();
    let raw = String::from_utf8(row.0).unwrap();
    assert!(!raw.contains("sk-persisted-secret"));

    // "Restart": a brand new store instance over the same database.
    let second = EnvelopeSecretStore::new(
        Arc::new(PgPlatformSecretStore::new(db.clone())),
        KeyRing::new(1, [5u8; 32]),
    );
    assert_eq!(
        second.resolve(&reference).await.unwrap().reveal(),
        "sk-persisted-secret"
    );

    // Delete removes the row and later reads are not-found.
    second.delete(&reference).await.unwrap();
    assert!(second.resolve(&reference).await.is_err());
    assert!(!second.exists(&reference).await.unwrap());
}

#[tokio::test]
async fn environment_refs_stay_read_only() {
    let _guard = TEST_LOCK.lock().await;
    let Some((_db, store)) = fresh_store().await else {
        return;
    };
    let env = SecretRef::env("FORGE_PG_STORE_TEST");
    let error = store
        .put(&env, SecretString::new("nope"))
        .await
        .unwrap_err();
    assert_eq!(error.code(), "SECRET_UNSUPPORTED");
}
