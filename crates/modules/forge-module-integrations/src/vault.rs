//! Encrypted connection + secret store.

use forge_auth::{AesGcmSecretCipher, SecretCipher};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct ConnectionRow {
    pub id: String,
    pub provider_key: String,
    pub kind: String,
    pub enabled: bool,
    pub config_json: Value,
    pub status: String,
    pub source: String,
    pub last_probe_at: Option<String>,
    pub last_probe_error: Option<String>,
    /// When any secret field was last set successfully (never plaintext).
    pub last_secret_rotated_at: Option<String>,
    /// Field keys that have a stored secret (never plaintext).
    pub secret_fields: Vec<String>,
}

#[async_trait::async_trait]
pub trait ConnectionStore: Send + Sync {
    async fn list(&self) -> Result<Vec<ConnectionRow>, String>;
    async fn get(&self, provider_key: &str) -> Result<Option<ConnectionRow>, String>;
    async fn upsert(
        &self,
        provider_key: &str,
        kind: &str,
        enabled: bool,
        config_json: Value,
        secrets: BTreeMap<String, Option<String>>,
    ) -> Result<ConnectionRow, String>;
    async fn set_enabled(&self, provider_key: &str, enabled: bool) -> Result<(), String>;
    async fn record_probe(
        &self,
        provider_key: &str,
        ok: bool,
        error: Option<String>,
    ) -> Result<(), String>;
    /// Persist HotSwap apply outcome (ok / apply_error) without inventing a probe.
    async fn record_apply(
        &self,
        provider_key: &str,
        ok: bool,
        error: Option<String>,
    ) -> Result<(), String>;
    /// Decrypt one secret field; `None` if unset.
    async fn secret(&self, provider_key: &str, field: &str) -> Result<Option<String>, String>;
    /// Decrypt one secret field by stable connection instance ID.
    async fn secret_by_connection(
        &self,
        connection_id: &str,
        field: &str,
    ) -> Result<Option<String>, String>;
}

/// In-memory store for tests / non-postgres hosts.
pub struct MemoryConnectionStore {
    cipher: Arc<dyn SecretCipher>,
    rows: tokio::sync::Mutex<BTreeMap<String, MemoryRow>>,
}

struct MemoryRow {
    id: String,
    kind: String,
    enabled: bool,
    config_json: Value,
    status: String,
    source: String,
    last_probe_at: Option<String>,
    last_probe_error: Option<String>,
    last_secret_rotated_at: Option<String>,
    secrets: BTreeMap<String, Vec<u8>>,
}

impl MemoryConnectionStore {
    pub fn new(cipher: Arc<dyn SecretCipher>) -> Self {
        Self {
            cipher,
            rows: tokio::sync::Mutex::new(BTreeMap::new()),
        }
    }

    pub fn with_pepper(pepper: &[u8]) -> Result<Self, String> {
        let key = sha256_key(pepper);
        let cipher: Arc<dyn SecretCipher> =
            Arc::new(AesGcmSecretCipher::new(&key).map_err(|e| e.to_string())?);
        Ok(Self::new(cipher))
    }
}

fn sha256_key(pepper: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(pepper);
    let mut key = [0u8; 32];
    key.copy_from_slice(&hash);
    key
}

fn to_row(provider_key: &str, r: &MemoryRow) -> ConnectionRow {
    ConnectionRow {
        id: r.id.clone(),
        provider_key: provider_key.to_string(),
        kind: r.kind.clone(),
        enabled: r.enabled,
        config_json: r.config_json.clone(),
        status: r.status.clone(),
        source: r.source.clone(),
        last_probe_at: r.last_probe_at.clone(),
        last_probe_error: r.last_probe_error.clone(),
        last_secret_rotated_at: r.last_secret_rotated_at.clone(),
        secret_fields: r.secrets.keys().cloned().collect(),
    }
}

fn secrets_touched(secrets: &BTreeMap<String, Option<String>>) -> bool {
    secrets
        .values()
        .any(|v| matches!(v, Some(s) if !s.is_empty()))
}

#[async_trait::async_trait]
impl ConnectionStore for MemoryConnectionStore {
    async fn list(&self) -> Result<Vec<ConnectionRow>, String> {
        let g = self.rows.lock().await;
        Ok(g.iter().map(|(k, v)| to_row(k, v)).collect())
    }

    async fn get(&self, provider_key: &str) -> Result<Option<ConnectionRow>, String> {
        let g = self.rows.lock().await;
        Ok(g.get(provider_key).map(|r| to_row(provider_key, r)))
    }

    async fn upsert(
        &self,
        provider_key: &str,
        kind: &str,
        enabled: bool,
        config_json: Value,
        secrets: BTreeMap<String, Option<String>>,
    ) -> Result<ConnectionRow, String> {
        let mut g = self.rows.lock().await;
        let rotated = secrets_touched(&secrets);
        let row = g
            .entry(provider_key.to_string())
            .or_insert_with(|| MemoryRow {
                id: Uuid::new_v4().to_string(),
                kind: kind.to_string(),
                enabled: false,
                config_json: json!({}),
                status: "unknown".into(),
                source: "db".into(),
                last_probe_at: None,
                last_probe_error: None,
                last_secret_rotated_at: None,
                secrets: BTreeMap::new(),
            });
        row.kind = kind.to_string();
        row.enabled = enabled;
        row.config_json = config_json;
        row.source = "db".into();
        row.status = "configured".into();
        row.last_probe_at = None;
        row.last_probe_error = None;
        for (k, v) in secrets {
            match v {
                None => {}
                Some(s) if s.is_empty() => {
                    row.secrets.remove(&k);
                }
                Some(s) => {
                    let ct = self
                        .cipher
                        .encrypt(s.as_bytes())
                        .map_err(|e| e.to_string())?;
                    row.secrets.insert(k, ct);
                }
            }
        }
        if rotated {
            row.last_secret_rotated_at = Some(chrono_like_now());
        }
        Ok(to_row(provider_key, row))
    }

    async fn set_enabled(&self, provider_key: &str, enabled: bool) -> Result<(), String> {
        let mut g = self.rows.lock().await;
        let row = g
            .get_mut(provider_key)
            .ok_or_else(|| format!("unknown provider `{provider_key}`"))?;
        row.enabled = enabled;
        Ok(())
    }

    async fn record_probe(
        &self,
        provider_key: &str,
        ok: bool,
        error: Option<String>,
    ) -> Result<(), String> {
        let mut g = self.rows.lock().await;
        let row = g
            .get_mut(provider_key)
            .ok_or_else(|| format!("unknown provider `{provider_key}`"))?;
        row.status = if ok { "ok" } else { "error" }.into();
        row.last_probe_at = Some(chrono_like_now());
        row.last_probe_error = error;
        Ok(())
    }

    async fn record_apply(
        &self,
        provider_key: &str,
        ok: bool,
        error: Option<String>,
    ) -> Result<(), String> {
        let mut g = self.rows.lock().await;
        let row = g
            .get_mut(provider_key)
            .ok_or_else(|| format!("unknown provider `{provider_key}`"))?;
        row.status = if ok { "applied" } else { "apply_error" }.into();
        row.last_probe_error = error;
        Ok(())
    }

    async fn secret(&self, provider_key: &str, field: &str) -> Result<Option<String>, String> {
        let g = self.rows.lock().await;
        let Some(row) = g.get(provider_key) else {
            return Ok(None);
        };
        let Some(ct) = row.secrets.get(field) else {
            return Ok(None);
        };
        let pt = self.cipher.decrypt(ct).map_err(|e| e.to_string())?;
        String::from_utf8(pt).map(Some).map_err(|e| e.to_string())
    }

    async fn secret_by_connection(
        &self,
        connection_id: &str,
        field: &str,
    ) -> Result<Option<String>, String> {
        let g = self.rows.lock().await;
        let Some(row) = g.values().find(|row| row.id == connection_id) else {
            return Ok(None);
        };
        let Some(ct) = row.secrets.get(field) else {
            return Ok(None);
        };
        let pt = self.cipher.decrypt(ct).map_err(|e| e.to_string())?;
        String::from_utf8(pt).map(Some).map_err(|e| e.to_string())
    }
}

fn chrono_like_now() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    secs.to_string()
}

#[cfg(feature = "postgres")]
mod pg {
    use super::*;
    use forge_data_postgres::PgDatabase;
    use sqlx::Row;

    pub struct PgConnectionStore {
        db: PgDatabase,
        cipher: Arc<dyn SecretCipher>,
    }

    impl PgConnectionStore {
        pub fn new(db: PgDatabase, cipher: Arc<dyn SecretCipher>) -> Self {
            Self { db, cipher }
        }

        pub fn with_pepper(db: PgDatabase, pepper: &[u8]) -> Result<Self, String> {
            let key = sha256_key(pepper);
            let cipher: Arc<dyn SecretCipher> =
                Arc::new(AesGcmSecretCipher::new(&key).map_err(|e| e.to_string())?);
            Ok(Self::new(db, cipher))
        }
    }

    async fn load_secret_keys(db: &PgDatabase, connection_id: &str) -> Result<Vec<String>, String> {
        let rows = sqlx::query(
            "SELECT field_key FROM forge_integration_secrets WHERE connection_id = $1 ORDER BY field_key",
        )
        .bind(connection_id)
        .fetch_all(db.pool())
        .await
        .map_err(|e| e.to_string())?;
        Ok(rows
            .into_iter()
            .map(|r| r.get::<String, _>("field_key"))
            .collect())
    }

    #[async_trait::async_trait]
    impl ConnectionStore for PgConnectionStore {
        async fn list(&self) -> Result<Vec<ConnectionRow>, String> {
            let rows = sqlx::query(
                r#"SELECT id, provider_key, kind, enabled, config_json, status, source,
                          last_probe_at::text AS last_probe_at, last_probe_error,
                          last_secret_rotated_at::text AS last_secret_rotated_at
                   FROM forge_integration_connections
                   ORDER BY kind, provider_key"#,
            )
            .fetch_all(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            let mut out = Vec::with_capacity(rows.len());
            for r in rows {
                let id: String = r.get("id");
                let secrets = load_secret_keys(&self.db, &id).await?;
                out.push(ConnectionRow {
                    id,
                    provider_key: r.get("provider_key"),
                    kind: r.get("kind"),
                    enabled: r.get("enabled"),
                    config_json: r.get("config_json"),
                    status: r.get("status"),
                    source: r.get("source"),
                    last_probe_at: r.get("last_probe_at"),
                    last_probe_error: r.get("last_probe_error"),
                    last_secret_rotated_at: r.get("last_secret_rotated_at"),
                    secret_fields: secrets,
                });
            }
            Ok(out)
        }

        async fn get(&self, provider_key: &str) -> Result<Option<ConnectionRow>, String> {
            let row = sqlx::query(
                r#"SELECT id, provider_key, kind, enabled, config_json, status, source,
                          last_probe_at::text AS last_probe_at, last_probe_error,
                          last_secret_rotated_at::text AS last_secret_rotated_at
                   FROM forge_integration_connections WHERE provider_key = $1"#,
            )
            .bind(provider_key)
            .fetch_optional(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            let Some(r) = row else {
                return Ok(None);
            };
            let id: String = r.get("id");
            let secrets = load_secret_keys(&self.db, &id).await?;
            Ok(Some(ConnectionRow {
                id,
                provider_key: r.get("provider_key"),
                kind: r.get("kind"),
                enabled: r.get("enabled"),
                config_json: r.get("config_json"),
                status: r.get("status"),
                source: r.get("source"),
                last_probe_at: r.get("last_probe_at"),
                last_probe_error: r.get("last_probe_error"),
                last_secret_rotated_at: r.get("last_secret_rotated_at"),
                secret_fields: secrets,
            }))
        }

        async fn upsert(
            &self,
            provider_key: &str,
            kind: &str,
            enabled: bool,
            config_json: Value,
            secrets: BTreeMap<String, Option<String>>,
        ) -> Result<ConnectionRow, String> {
            let rotated = secrets_touched(&secrets);
            let id = Uuid::new_v4().to_string();
            let row = if rotated {
                sqlx::query(
                    r#"INSERT INTO forge_integration_connections
                         (id, provider_key, kind, enabled, config_json, status, source,
                          last_secret_rotated_at, updated_at)
                       VALUES ($1, $2, $3, $4, $5, 'configured', 'db', NOW(), NOW())
                       ON CONFLICT (provider_key) DO UPDATE SET
                         kind = EXCLUDED.kind,
                         enabled = EXCLUDED.enabled,
                         config_json = EXCLUDED.config_json,
                         status = 'configured',
                         last_probe_at = NULL,
                         last_probe_error = NULL,
                         source = 'db',
                         last_secret_rotated_at = NOW(),
                         updated_at = NOW()
                       RETURNING id"#,
                )
                .bind(&id)
                .bind(provider_key)
                .bind(kind)
                .bind(enabled)
                .bind(&config_json)
                .fetch_one(self.db.pool())
                .await
                .map_err(|e| e.to_string())?
            } else {
                sqlx::query(
                    r#"INSERT INTO forge_integration_connections
                         (id, provider_key, kind, enabled, config_json, status, source, updated_at)
                       VALUES ($1, $2, $3, $4, $5, 'configured', 'db', NOW())
                       ON CONFLICT (provider_key) DO UPDATE SET
                         kind = EXCLUDED.kind,
                         enabled = EXCLUDED.enabled,
                         config_json = EXCLUDED.config_json,
                         status = 'configured',
                         last_probe_at = NULL,
                         last_probe_error = NULL,
                         source = 'db',
                         updated_at = NOW()
                       RETURNING id"#,
                )
                .bind(&id)
                .bind(provider_key)
                .bind(kind)
                .bind(enabled)
                .bind(&config_json)
                .fetch_one(self.db.pool())
                .await
                .map_err(|e| e.to_string())?
            };
            let connection_id: String = row.get("id");

            for (field, value) in secrets {
                match value {
                    None => {}
                    Some(s) if s.is_empty() => {
                        sqlx::query(
                            "DELETE FROM forge_integration_secrets WHERE connection_id = $1 AND field_key = $2",
                        )
                        .bind(&connection_id)
                        .bind(&field)
                        .execute(self.db.pool())
                        .await
                        .map_err(|e| e.to_string())?;
                    }
                    Some(s) => {
                        let ct = self
                            .cipher
                            .encrypt(s.as_bytes())
                            .map_err(|e| e.to_string())?;
                        sqlx::query(
                            r#"INSERT INTO forge_integration_secrets (connection_id, field_key, ciphertext, updated_at)
                               VALUES ($1, $2, $3, NOW())
                               ON CONFLICT (connection_id, field_key) DO UPDATE SET
                                 ciphertext = EXCLUDED.ciphertext,
                                 updated_at = NOW()"#,
                        )
                        .bind(&connection_id)
                        .bind(&field)
                        .bind(&ct)
                        .execute(self.db.pool())
                        .await
                        .map_err(|e| e.to_string())?;
                    }
                }
            }

            self.get(provider_key)
                .await?
                .ok_or_else(|| "upsert vanished".into())
        }

        async fn set_enabled(&self, provider_key: &str, enabled: bool) -> Result<(), String> {
            let n = sqlx::query(
                "UPDATE forge_integration_connections SET enabled = $2, updated_at = NOW() WHERE provider_key = $1",
            )
            .bind(provider_key)
            .bind(enabled)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?
            .rows_affected();
            if n == 0 {
                return Err(format!("unknown provider `{provider_key}`"));
            }
            Ok(())
        }

        async fn record_probe(
            &self,
            provider_key: &str,
            ok: bool,
            error: Option<String>,
        ) -> Result<(), String> {
            let status = if ok { "ok" } else { "error" };
            sqlx::query(
                r#"UPDATE forge_integration_connections
                   SET status = $2, last_probe_at = NOW(), last_probe_error = $3, updated_at = NOW()
                   WHERE provider_key = $1"#,
            )
            .bind(provider_key)
            .bind(status)
            .bind(error)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(())
        }

        async fn record_apply(
            &self,
            provider_key: &str,
            ok: bool,
            error: Option<String>,
        ) -> Result<(), String> {
            let status = if ok { "applied" } else { "apply_error" };
            sqlx::query(
                r#"UPDATE forge_integration_connections
                   SET status = $2, last_probe_error = $3, updated_at = NOW()
                   WHERE provider_key = $1"#,
            )
            .bind(provider_key)
            .bind(status)
            .bind(error)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(())
        }

        async fn secret(&self, provider_key: &str, field: &str) -> Result<Option<String>, String> {
            let row = sqlx::query(
                r#"SELECT s.ciphertext
                   FROM forge_integration_secrets s
                   JOIN forge_integration_connections c ON c.id = s.connection_id
                   WHERE c.provider_key = $1 AND s.field_key = $2"#,
            )
            .bind(provider_key)
            .bind(field)
            .fetch_optional(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            let Some(r) = row else {
                return Ok(None);
            };
            let ct: Vec<u8> = r.get("ciphertext");
            let pt = self.cipher.decrypt(&ct).map_err(|e| e.to_string())?;
            String::from_utf8(pt).map(Some).map_err(|e| e.to_string())
        }

        async fn secret_by_connection(
            &self,
            connection_id: &str,
            field: &str,
        ) -> Result<Option<String>, String> {
            let row: Option<(Vec<u8>,)> = sqlx::query_as(
                r#"SELECT ciphertext
                   FROM forge_integration_secrets
                   WHERE connection_id = $1 AND field_key = $2"#,
            )
            .bind(connection_id)
            .bind(field)
            .fetch_optional(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            let Some((ct,)) = row else {
                return Ok(None);
            };
            let pt = self.cipher.decrypt(&ct).map_err(|e| e.to_string())?;
            String::from_utf8(pt).map(Some).map_err(|e| e.to_string())
        }
    }
}

#[cfg(feature = "postgres")]
pub use pg::PgConnectionStore;
