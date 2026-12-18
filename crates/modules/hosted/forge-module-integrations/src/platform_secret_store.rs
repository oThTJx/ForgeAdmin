//! Durable platform secret storage (W8-2b): ciphertext rows behind the
//! `SecretStore` port, sealed by the host's AEAD envelope.

#[cfg(feature = "postgres")]
use forge_secret::{EnvSecretStore, SecretError, SecretRef, SecretString};

#[cfg(feature = "postgres")]
use forge_data_postgres::PgDatabase;

pub const PLATFORM_SECRETS_MIGRATION: &str = include_str!("migrations/0002_platform_secrets.sql");

/// Environment refs are still resolved from the process environment; vault
/// paths are stored as ciphertext rows.
#[cfg(feature = "postgres")]
pub struct PgPlatformSecretStore {
    db: PgDatabase,
}

#[cfg(feature = "postgres")]
impl PgPlatformSecretStore {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }

    pub async fn ensure_schema(&self) -> Result<(), String> {
        sqlx::raw_sql(sqlx::AssertSqlSafe(PLATFORM_SECRETS_MIGRATION))
            .execute(self.db.pool())
            .await
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}

#[cfg(feature = "postgres")]
#[async_trait::async_trait]
impl forge_secret::SecretStore for PgPlatformSecretStore {
    async fn resolve(&self, reference: &SecretRef) -> Result<SecretString, SecretError> {
        match reference {
            SecretRef::Env(_) => EnvSecretStore::new().resolve(reference).await,
            SecretRef::Vault(path) => {
                let row: Option<(Vec<u8>,)> =
                    sqlx::query_as("SELECT ciphertext FROM forge_platform_secrets WHERE path = $1")
                        .bind(path)
                        .fetch_optional(self.db.pool())
                        .await
                        .map_err(|error| {
                            SecretError::new("SECRET_STORE_UNAVAILABLE", error.to_string())
                        })?;
                let Some((ciphertext,)) = row else {
                    return Err(SecretError::not_found(reference));
                };
                String::from_utf8(ciphertext)
                    .map(SecretString::new)
                    .map_err(|_| {
                        SecretError::new("SECRET_DECRYPT_FAILED", "sealed row is not valid UTF-8")
                    })
            }
        }
    }

    async fn put(&self, reference: &SecretRef, value: SecretString) -> Result<(), SecretError> {
        match reference {
            SecretRef::Env(_) => Err(SecretError::new(
                "SECRET_UNSUPPORTED",
                "environment refs are read-only",
            )),
            SecretRef::Vault(path) => {
                sqlx::query(
                    r#"INSERT INTO forge_platform_secrets (path, ciphertext, updated_at)
                       VALUES ($1, $2, now())
                       ON CONFLICT (path) DO UPDATE
                       SET ciphertext = EXCLUDED.ciphertext, updated_at = now()"#,
                )
                .bind(path)
                .bind(value.reveal().as_bytes().to_vec())
                .execute(self.db.pool())
                .await
                .map(|_| ())
                .map_err(|error| SecretError::new("SECRET_WRITE_FAILED", error.to_string()))
            }
        }
    }

    async fn delete(&self, reference: &SecretRef) -> Result<(), SecretError> {
        match reference {
            SecretRef::Env(_) => Ok(()),
            SecretRef::Vault(path) => {
                sqlx::query("DELETE FROM forge_platform_secrets WHERE path = $1")
                    .bind(path)
                    .execute(self.db.pool())
                    .await
                    .map(|_| ())
                    .map_err(|error| SecretError::new("SECRET_DELETE_FAILED", error.to_string()))
            }
        }
    }

    async fn exists(&self, reference: &SecretRef) -> Result<bool, SecretError> {
        match reference {
            SecretRef::Env(_) => Ok(false),
            SecretRef::Vault(path) => {
                let row: Option<(i32,)> =
                    sqlx::query_as("SELECT 1 FROM forge_platform_secrets WHERE path = $1")
                        .bind(path)
                        .fetch_optional(self.db.pool())
                        .await
                        .map_err(|error| {
                            SecretError::new("SECRET_STORE_UNAVAILABLE", error.to_string())
                        })?;
                Ok(row.is_some())
            }
        }
    }
}

/// Platform secrets for a DB-backed deployment: env resolution plus durable
/// vault rows. The host still wraps the result in the AEAD envelope.
#[cfg(feature = "postgres")]
pub fn platform_secrets_with_db(db: PgDatabase) -> std::sync::Arc<dyn forge_secret::SecretStore> {
    std::sync::Arc::new(forge_secret::CompositeSecretStore::new(
        EnvSecretStore::new(),
        PgPlatformSecretStore::new(db),
    ))
}
