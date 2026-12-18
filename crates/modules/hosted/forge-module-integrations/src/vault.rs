//! Encrypted connection + secret store.

use forge_auth::{AesGcmSecretCipher, SecretCipher};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

/// Explicit connection data scope (tenant-product scoping design §1.3).
///
/// Deployment rows are platform self-use (`tenant_id IS NULL`); tenant rows are
/// explicit tenant-level config; tenant-product rows are product-instance config
/// bound to both tenant and stable `tenant_product_id`. Every store operation
/// takes an explicit scope — there is no cross-scope fallback.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ConnectionScope {
    Deployment,
    Tenant(String),
    TenantProduct {
        tenant_id: String,
        tenant_product_id: String,
    },
}

impl ConnectionScope {
    pub const fn deployment() -> Self {
        Self::Deployment
    }

    pub fn tenant(tenant_id: impl Into<String>) -> Result<Self, String> {
        let tenant_id = tenant_id.into();
        let trimmed = tenant_id.trim();
        if trimmed.is_empty() {
            return Err("connection scope tenant requires tenant_id".into());
        }
        Ok(Self::Tenant(trimmed.to_string()))
    }

    pub fn tenant_product(
        tenant_id: impl Into<String>,
        tenant_product_id: impl Into<String>,
    ) -> Result<Self, String> {
        let tenant_id = tenant_id.into();
        let tenant_product_id = tenant_product_id.into();
        let tenant = tenant_id.trim();
        let product = tenant_product_id.trim();
        if tenant.is_empty() {
            return Err("connection scope tenant_product requires tenant_id".into());
        }
        if product.is_empty() {
            return Err("connection scope tenant_product requires tenant_product_id".into());
        }
        Ok(Self::TenantProduct {
            tenant_id: tenant.to_string(),
            tenant_product_id: product.to_string(),
        })
    }

    /// Map a record tenant id (`None`/empty = deployment) to an explicit scope.
    /// Resolve the runtime scope for `tenant_id` from the trusted task-local
    /// product context when it belongs to that tenant (product shell); otherwise
    /// fall back to the tenant scope.
    pub fn for_current_context(tenant_id: &str) -> Result<Self, String> {
        if let Some(scope) = forge_kernel::core::current_tenant_product() {
            if scope.tenant_id.as_str() == tenant_id {
                return Self::tenant_product(tenant_id.to_string(), scope.tenant_product_id);
            }
        }
        Self::for_tenant_id(Some(tenant_id))
    }

    pub fn for_tenant_id(tenant_id: Option<&str>) -> Result<Self, String> {
        match tenant_id.map(str::trim).filter(|id| !id.is_empty()) {
            Some(tenant) => Self::tenant(tenant),
            None => Ok(Self::Deployment),
        }
    }

    /// Map optional scope columns to an explicit scope (deployment | tenant |
    /// tenant_product). A product id without a tenant is rejected.
    pub fn for_scope_columns(
        tenant_id: Option<&str>,
        tenant_product_id: Option<&str>,
    ) -> Result<Self, String> {
        let tenant = tenant_id.map(str::trim).filter(|id| !id.is_empty());
        let product = tenant_product_id
            .map(str::trim)
            .filter(|id| !id.is_empty());
        match (tenant, product) {
            (None, None) => Ok(Self::Deployment),
            (Some(tenant), None) => Self::tenant(tenant),
            (Some(tenant), Some(product)) => Self::tenant_product(tenant, product),
            (None, Some(_)) => Err("connection scope tenant_product requires tenant_id".into()),
        }
    }

    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Deployment => "deployment",
            Self::Tenant(_) => "tenant",
            Self::TenantProduct { .. } => "tenant_product",
        }
    }

    pub fn tenant_id(&self) -> Option<&str> {
        match self {
            Self::Deployment => None,
            Self::Tenant(tenant) => Some(tenant.as_str()),
            Self::TenantProduct { tenant_id, .. } => Some(tenant_id.as_str()),
        }
    }

    pub fn tenant_product_id(&self) -> Option<&str> {
        match self {
            Self::Deployment | Self::Tenant(_) => None,
            Self::TenantProduct {
                tenant_product_id, ..
            } => Some(tenant_product_id.as_str()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ConnectionRow {
    pub id: String,
    pub data_scope: String,
    pub tenant_id: Option<String>,
    pub tenant_product_id: Option<String>,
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
    async fn list(&self, scope: &ConnectionScope) -> Result<Vec<ConnectionRow>, String>;
    async fn get(
        &self,
        scope: &ConnectionScope,
        provider_key: &str,
    ) -> Result<Option<ConnectionRow>, String>;
    async fn upsert(
        &self,
        scope: &ConnectionScope,
        provider_key: &str,
        kind: &str,
        enabled: bool,
        config_json: Value,
        secrets: BTreeMap<String, Option<String>>,
    ) -> Result<ConnectionRow, String>;
    async fn set_enabled(
        &self,
        scope: &ConnectionScope,
        provider_key: &str,
        enabled: bool,
    ) -> Result<(), String>;
    async fn record_probe(
        &self,
        scope: &ConnectionScope,
        provider_key: &str,
        ok: bool,
        error: Option<String>,
    ) -> Result<(), String>;
    /// Persist HotSwap apply outcome (ok / apply_error) without inventing a probe.
    async fn record_apply(
        &self,
        scope: &ConnectionScope,
        provider_key: &str,
        ok: bool,
        error: Option<String>,
    ) -> Result<(), String>;
    /// Decrypt one secret field; `None` if unset in this scope.
    async fn secret(
        &self,
        scope: &ConnectionScope,
        provider_key: &str,
        field: &str,
    ) -> Result<Option<String>, String>;
    /// Decrypt one secret field by stable connection instance ID within a scope.
    async fn secret_by_connection(
        &self,
        scope: &ConnectionScope,
        connection_id: &str,
        field: &str,
    ) -> Result<Option<String>, String>;
}

/// In-memory store for tests / non-postgres hosts.
pub struct MemoryConnectionStore {
    cipher: Arc<dyn SecretCipher>,
    rows: tokio::sync::Mutex<BTreeMap<(ConnectionScope, String), MemoryRow>>,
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

fn to_row(scope: &ConnectionScope, provider_key: &str, r: &MemoryRow) -> ConnectionRow {
    ConnectionRow {
        id: r.id.clone(),
        data_scope: scope.as_str().to_string(),
        tenant_id: scope.tenant_id().map(str::to_string),
        tenant_product_id: scope.tenant_product_id().map(str::to_string),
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

fn key(scope: &ConnectionScope, provider_key: &str) -> (ConnectionScope, String) {
    (scope.clone(), provider_key.to_string())
}

#[async_trait::async_trait]
impl ConnectionStore for MemoryConnectionStore {
    async fn list(&self, scope: &ConnectionScope) -> Result<Vec<ConnectionRow>, String> {
        let g = self.rows.lock().await;
        Ok(g.iter()
            .filter(|((row_scope, _), _)| row_scope == scope)
            .map(|((_, provider_key), row)| to_row(scope, provider_key, row))
            .collect())
    }

    async fn get(
        &self,
        scope: &ConnectionScope,
        provider_key: &str,
    ) -> Result<Option<ConnectionRow>, String> {
        let g = self.rows.lock().await;
        Ok(g.get(&key(scope, provider_key))
            .map(|r| to_row(scope, provider_key, r)))
    }

    async fn upsert(
        &self,
        scope: &ConnectionScope,
        provider_key: &str,
        kind: &str,
        enabled: bool,
        config_json: Value,
        secrets: BTreeMap<String, Option<String>>,
    ) -> Result<ConnectionRow, String> {
        let mut g = self.rows.lock().await;
        let rotated = secrets_touched(&secrets);
        let row = g
            .entry(key(scope, provider_key))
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
            row.last_secret_rotated_at = Some(utc_now_rfc3339());
        }
        Ok(to_row(scope, provider_key, row))
    }

    async fn set_enabled(
        &self,
        scope: &ConnectionScope,
        provider_key: &str,
        enabled: bool,
    ) -> Result<(), String> {
        let mut g = self.rows.lock().await;
        let row = g
            .get_mut(&key(scope, provider_key))
            .ok_or_else(|| format!("unknown provider `{provider_key}`"))?;
        row.enabled = enabled;
        Ok(())
    }

    async fn record_probe(
        &self,
        scope: &ConnectionScope,
        provider_key: &str,
        ok: bool,
        error: Option<String>,
    ) -> Result<(), String> {
        let mut g = self.rows.lock().await;
        let row = g
            .get_mut(&key(scope, provider_key))
            .ok_or_else(|| format!("unknown provider `{provider_key}`"))?;
        row.status = if ok { "ok" } else { "error" }.into();
        row.last_probe_at = Some(utc_now_rfc3339());
        row.last_probe_error = error;
        Ok(())
    }

    async fn record_apply(
        &self,
        scope: &ConnectionScope,
        provider_key: &str,
        ok: bool,
        error: Option<String>,
    ) -> Result<(), String> {
        let mut g = self.rows.lock().await;
        let row = g
            .get_mut(&key(scope, provider_key))
            .ok_or_else(|| format!("unknown provider `{provider_key}`"))?;
        row.status = if ok { "applied" } else { "apply_error" }.into();
        row.last_probe_error = error;
        Ok(())
    }

    async fn secret(
        &self,
        scope: &ConnectionScope,
        provider_key: &str,
        field: &str,
    ) -> Result<Option<String>, String> {
        let g = self.rows.lock().await;
        let Some(row) = g.get(&key(scope, provider_key)) else {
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
        scope: &ConnectionScope,
        connection_id: &str,
        field: &str,
    ) -> Result<Option<String>, String> {
        let g = self.rows.lock().await;
        let Some((_, row)) = g
            .iter()
            .find(|((row_scope, _), row)| row_scope == scope && row.id == connection_id)
        else {
            return Ok(None);
        };
        let Some(ct) = row.secrets.get(field) else {
            return Ok(None);
        };
        let pt = self.cipher.decrypt(ct).map_err(|e| e.to_string())?;
        String::from_utf8(pt).map(Some).map_err(|e| e.to_string())
    }
}

fn utc_now_rfc3339() -> String {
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
        async fn list(&self, scope: &ConnectionScope) -> Result<Vec<ConnectionRow>, String> {
            let rows = sqlx::query(
                r#"SELECT id, provider_key, kind, enabled, config_json, status, source,
                          last_probe_at::text AS last_probe_at, last_probe_error,
                          last_secret_rotated_at::text AS last_secret_rotated_at
                   FROM forge_integration_connections
                   WHERE data_scope = $1
                     AND ((data_scope = 'deployment' AND tenant_id IS NULL AND tenant_product_id IS NULL)
                          OR (data_scope = 'tenant' AND tenant_id = $2 AND tenant_product_id IS NULL)
                          OR (data_scope = 'tenant_product' AND tenant_id = $2 AND tenant_product_id = $3))
                   ORDER BY kind, provider_key"#,
            )
            .bind(scope.as_str())
            .bind(scope.tenant_id())
            .bind(scope.tenant_product_id())
            .fetch_all(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            let mut out = Vec::with_capacity(rows.len());
            for r in rows {
                let id: String = r.get("id");
                let secrets = load_secret_keys(&self.db, &id).await?;
                out.push(ConnectionRow {
                    id,
                    data_scope: scope.as_str().to_string(),
                    tenant_id: scope.tenant_id().map(str::to_string),
                    tenant_product_id: scope.tenant_product_id().map(str::to_string),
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

        async fn get(
            &self,
            scope: &ConnectionScope,
            provider_key: &str,
        ) -> Result<Option<ConnectionRow>, String> {
            let row = sqlx::query(
                r#"SELECT id, provider_key, kind, enabled, config_json, status, source,
                          last_probe_at::text AS last_probe_at, last_probe_error,
                          last_secret_rotated_at::text AS last_secret_rotated_at
                   FROM forge_integration_connections
                   WHERE provider_key = $1 AND data_scope = $2
                     AND ((data_scope = 'deployment' AND tenant_id IS NULL AND tenant_product_id IS NULL)
                          OR (data_scope = 'tenant' AND tenant_id = $3 AND tenant_product_id IS NULL)
                          OR (data_scope = 'tenant_product' AND tenant_id = $3 AND tenant_product_id = $4))"#,
            )
            .bind(provider_key)
            .bind(scope.as_str())
            .bind(scope.tenant_id())
            .bind(scope.tenant_product_id())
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
                data_scope: scope.as_str().to_string(),
                tenant_id: scope.tenant_id().map(str::to_string),
                tenant_product_id: scope.tenant_product_id().map(str::to_string),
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
            scope: &ConnectionScope,
            provider_key: &str,
            kind: &str,
            enabled: bool,
            config_json: Value,
            secrets: BTreeMap<String, Option<String>>,
        ) -> Result<ConnectionRow, String> {
            let rotated = secrets_touched(&secrets);
            let id = Uuid::new_v4().to_string();
            let sql: &'static str = match (scope, rotated) {
                (ConnectionScope::Deployment, true) => r#"INSERT INTO forge_integration_connections
                     (id, data_scope, tenant_id, tenant_product_id, provider_key, kind, enabled, config_json,
                      status, source, last_secret_rotated_at, updated_at)
                   VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'configured', 'db', NOW(), NOW())
                   ON CONFLICT (provider_key) WHERE data_scope = 'deployment' DO UPDATE SET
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
                (ConnectionScope::Deployment, false) => r#"INSERT INTO forge_integration_connections
                     (id, data_scope, tenant_id, tenant_product_id, provider_key, kind, enabled, config_json,
                      status, source, updated_at)
                   VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'configured', 'db', NOW())
                   ON CONFLICT (provider_key) WHERE data_scope = 'deployment' DO UPDATE SET
                     kind = EXCLUDED.kind,
                     enabled = EXCLUDED.enabled,
                     config_json = EXCLUDED.config_json,
                     status = 'configured',
                     last_probe_at = NULL,
                     last_probe_error = NULL,
                     source = 'db',
                     updated_at = NOW()
                   RETURNING id"#,
                (ConnectionScope::Tenant(_), true) => r#"INSERT INTO forge_integration_connections
                     (id, data_scope, tenant_id, tenant_product_id, provider_key, kind, enabled, config_json,
                      status, source, last_secret_rotated_at, updated_at)
                   VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'configured', 'db', NOW(), NOW())
                   ON CONFLICT (tenant_id, provider_key) WHERE data_scope = 'tenant' DO UPDATE SET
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
                (ConnectionScope::Tenant(_), false) => r#"INSERT INTO forge_integration_connections
                     (id, data_scope, tenant_id, tenant_product_id, provider_key, kind, enabled, config_json,
                      status, source, updated_at)
                   VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'configured', 'db', NOW())
                   ON CONFLICT (tenant_id, provider_key) WHERE data_scope = 'tenant' DO UPDATE SET
                     kind = EXCLUDED.kind,
                     enabled = EXCLUDED.enabled,
                     config_json = EXCLUDED.config_json,
                     status = 'configured',
                     last_probe_at = NULL,
                     last_probe_error = NULL,
                     source = 'db',
                     updated_at = NOW()
                   RETURNING id"#,
                (ConnectionScope::TenantProduct { .. }, true) => r#"INSERT INTO forge_integration_connections
                     (id, data_scope, tenant_id, tenant_product_id, provider_key, kind, enabled, config_json,
                      status, source, last_secret_rotated_at, updated_at)
                   VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'configured', 'db', NOW(), NOW())
                   ON CONFLICT (tenant_product_id, provider_key) WHERE data_scope = 'tenant_product' DO UPDATE SET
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
                (ConnectionScope::TenantProduct { .. }, false) => r#"INSERT INTO forge_integration_connections
                     (id, data_scope, tenant_id, tenant_product_id, provider_key, kind, enabled, config_json,
                      status, source, updated_at)
                   VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'configured', 'db', NOW())
                   ON CONFLICT (tenant_product_id, provider_key) WHERE data_scope = 'tenant_product' DO UPDATE SET
                     kind = EXCLUDED.kind,
                     enabled = EXCLUDED.enabled,
                     config_json = EXCLUDED.config_json,
                     status = 'configured',
                     last_probe_at = NULL,
                     last_probe_error = NULL,
                     source = 'db',
                     updated_at = NOW()
                   RETURNING id"#,
            };
            let row = sqlx::query(sql)
                .bind(&id)
                .bind(scope.as_str())
                .bind(scope.tenant_id())
                .bind(scope.tenant_product_id())
                .bind(provider_key)
                .bind(kind)
                .bind(enabled)
                .bind(&config_json)
                .fetch_one(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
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

            self.get(scope, provider_key)
                .await?
                .ok_or_else(|| "upsert vanished".into())
        }

        async fn set_enabled(
            &self,
            scope: &ConnectionScope,
            provider_key: &str,
            enabled: bool,
        ) -> Result<(), String> {
            let n = sqlx::query(
                r#"UPDATE forge_integration_connections
                   SET enabled = $3, updated_at = NOW()
                   WHERE provider_key = $1 AND data_scope = $2
                     AND ((data_scope = 'deployment' AND tenant_id IS NULL AND tenant_product_id IS NULL)
                          OR (data_scope = 'tenant' AND tenant_id = $4 AND tenant_product_id IS NULL)
                          OR (data_scope = 'tenant_product' AND tenant_id = $4 AND tenant_product_id = $5))"#,
            )
            .bind(provider_key)
            .bind(scope.as_str())
            .bind(enabled)
            .bind(scope.tenant_id())
            .bind(scope.tenant_product_id())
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
            scope: &ConnectionScope,
            provider_key: &str,
            ok: bool,
            error: Option<String>,
        ) -> Result<(), String> {
            let status = if ok { "ok" } else { "error" };
            sqlx::query(
                r#"UPDATE forge_integration_connections
                   SET status = $3, last_probe_at = NOW(), last_probe_error = $4, updated_at = NOW()
                   WHERE provider_key = $1 AND data_scope = $2
                     AND ((data_scope = 'deployment' AND tenant_id IS NULL AND tenant_product_id IS NULL)
                          OR (data_scope = 'tenant' AND tenant_id = $5 AND tenant_product_id IS NULL)
                          OR (data_scope = 'tenant_product' AND tenant_id = $5 AND tenant_product_id = $6))"#,
            )
            .bind(provider_key)
            .bind(scope.as_str())
            .bind(status)
            .bind(error)
            .bind(scope.tenant_id())
            .bind(scope.tenant_product_id())
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(())
        }

        async fn record_apply(
            &self,
            scope: &ConnectionScope,
            provider_key: &str,
            ok: bool,
            error: Option<String>,
        ) -> Result<(), String> {
            let status = if ok { "applied" } else { "apply_error" };
            sqlx::query(
                r#"UPDATE forge_integration_connections
                   SET status = $3, last_probe_error = $4, updated_at = NOW()
                   WHERE provider_key = $1 AND data_scope = $2
                     AND ((data_scope = 'deployment' AND tenant_id IS NULL AND tenant_product_id IS NULL)
                          OR (data_scope = 'tenant' AND tenant_id = $5 AND tenant_product_id IS NULL)
                          OR (data_scope = 'tenant_product' AND tenant_id = $5 AND tenant_product_id = $6))"#,
            )
            .bind(provider_key)
            .bind(scope.as_str())
            .bind(status)
            .bind(error)
            .bind(scope.tenant_id())
            .bind(scope.tenant_product_id())
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(())
        }

        async fn secret(
            &self,
            scope: &ConnectionScope,
            provider_key: &str,
            field: &str,
        ) -> Result<Option<String>, String> {
            let row = sqlx::query(
                r#"SELECT s.ciphertext
                   FROM forge_integration_secrets s
                   JOIN forge_integration_connections c ON c.id = s.connection_id
                   WHERE c.provider_key = $1 AND s.field_key = $2
                     AND c.data_scope = $3
                     AND ((c.data_scope = 'deployment' AND c.tenant_id IS NULL AND c.tenant_product_id IS NULL)
                          OR (c.data_scope = 'tenant' AND c.tenant_id = $4 AND c.tenant_product_id IS NULL)
                          OR (c.data_scope = 'tenant_product' AND c.tenant_id = $4 AND c.tenant_product_id = $5))"#,
            )
            .bind(provider_key)
            .bind(field)
            .bind(scope.as_str())
            .bind(scope.tenant_id())
            .bind(scope.tenant_product_id())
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
            scope: &ConnectionScope,
            connection_id: &str,
            field: &str,
        ) -> Result<Option<String>, String> {
            let row = sqlx::query(
                r#"SELECT s.ciphertext
                   FROM forge_integration_secrets s
                   JOIN forge_integration_connections c ON c.id = s.connection_id
                   WHERE s.connection_id = $1 AND s.field_key = $2
                     AND c.data_scope = $3
                     AND ((c.data_scope = 'deployment' AND c.tenant_id IS NULL AND c.tenant_product_id IS NULL)
                          OR (c.data_scope = 'tenant' AND c.tenant_id = $4 AND c.tenant_product_id IS NULL)
                          OR (c.data_scope = 'tenant_product' AND c.tenant_id = $4 AND c.tenant_product_id = $5))"#,
            )
            .bind(connection_id)
            .bind(field)
            .bind(scope.as_str())
            .bind(scope.tenant_id())
            .bind(scope.tenant_product_id())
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
    }
}

#[cfg(feature = "postgres")]
pub use pg::PgConnectionStore;
