//! Durable API key store (issue / list / revoke / authenticate).

#[cfg(feature = "postgres")]
use forge_auth::{unix_now, AuthResult};
use forge_auth::{ApiKeyAuthenticator, ApiKeyError, ApiKeyMetadata, IssuedApiKey};
use forge_contracts::capability::TenantScope;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub type ApiKeyFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

#[cfg(feature = "postgres")]
fn tenant_columns(tenant: &TenantScope) -> (&'static str, Option<String>) {
    match tenant {
        TenantScope::Tenant(id) => ("tenant", Some(id.as_str().to_string())),
        TenantScope::Global => ("global", None),
    }
}

#[cfg(feature = "postgres")]
fn tenant_from_columns(scope: String, tenant_id: Option<String>) -> Result<TenantScope, String> {
    match scope.as_str() {
        "tenant" => TenantScope::from_raw(tenant_id.as_deref()),
        "global" => Ok(TenantScope::Global),
        other => Err(format!("invalid api key tenant scope: {other}")),
    }
}

pub trait ApiKeyStore: Send + Sync {
    fn issue<'a>(
        &'a self,
        actor: &'a str,
        scopes: Vec<String>,
        expires_at: Option<u64>,
        tenant: TenantScope,
    ) -> ApiKeyFuture<'a, IssuedApiKey>;
    /// Issue a key confined to a tenant-product instance and/or feature.
    /// Stores that cannot persist the binding fall back to an unbound key.
    fn issue_scoped<'a>(
        &'a self,
        actor: &'a str,
        scopes: Vec<String>,
        expires_at: Option<u64>,
        tenant: TenantScope,
        tenant_product_id: Option<String>,
        feature: Option<String>,
    ) -> ApiKeyFuture<'a, IssuedApiKey> {
        let _ = (tenant_product_id, feature);
        self.issue(actor, scopes, expires_at, tenant)
    }
    fn list_for_actor<'a>(&'a self, actor: &'a str) -> ApiKeyFuture<'a, Vec<ApiKeyMetadata>>;
    fn revoke<'a>(&'a self, id: &'a str, actor: Option<&'a str>) -> ApiKeyFuture<'a, ()>;
    fn authenticate<'a>(
        &'a self,
        raw_key: &'a str,
        required_scopes: &'a [String],
    ) -> ApiKeyFuture<'a, Result<ApiKeyMetadata, ApiKeyError>>;
}

pub type SharedApiKeys = Arc<dyn ApiKeyStore>;

/// In-memory store wrapping [`ApiKeyAuthenticator`].
pub struct MemoryApiKeyStore {
    inner: ApiKeyAuthenticator,
}

impl MemoryApiKeyStore {
    pub fn new(pepper: impl AsRef<[u8]>) -> Self {
        Self {
            inner: ApiKeyAuthenticator::new(pepper),
        }
    }
}

impl ApiKeyStore for MemoryApiKeyStore {
    fn issue<'a>(
        &'a self,
        actor: &'a str,
        scopes: Vec<String>,
        expires_at: Option<u64>,
        tenant: TenantScope,
    ) -> ApiKeyFuture<'a, IssuedApiKey> {
        Box::pin(async move {
            self.inner
                .issue(actor, scopes, expires_at, tenant)
                .map_err(|e| e.to_string())
        })
    }

    fn issue_scoped<'a>(
        &'a self,
        actor: &'a str,
        scopes: Vec<String>,
        expires_at: Option<u64>,
        tenant: TenantScope,
        tenant_product_id: Option<String>,
        feature: Option<String>,
    ) -> ApiKeyFuture<'a, IssuedApiKey> {
        Box::pin(async move {
            self.inner
                .issue_scoped(
                    actor,
                    scopes,
                    expires_at,
                    tenant,
                    tenant_product_id,
                    feature,
                )
                .map_err(|e| e.to_string())
        })
    }

    fn list_for_actor<'a>(&'a self, actor: &'a str) -> ApiKeyFuture<'a, Vec<ApiKeyMetadata>> {
        // Memory authenticator has no list-all; inspect via undocumented scan not available.
        // Product path uses Pg; memory returns empty for tests that only issue/auth.
        let _ = actor;
        Box::pin(async { Ok(Vec::new()) })
    }

    fn revoke<'a>(&'a self, id: &'a str, _actor: Option<&'a str>) -> ApiKeyFuture<'a, ()> {
        Box::pin(async move {
            self.inner.revoke(id).map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    fn authenticate<'a>(
        &'a self,
        raw_key: &'a str,
        required_scopes: &'a [String],
    ) -> ApiKeyFuture<'a, Result<ApiKeyMetadata, ApiKeyError>> {
        Box::pin(async move { Ok(self.inner.authenticate(raw_key, required_scopes)) })
    }
}

#[cfg(feature = "postgres")]
mod pg {
    use super::*;
    use forge_data_postgres::PgDatabase;
    use hmac::{Hmac, Mac};
    use rand_core::{OsRng, RngCore};
    use serde_json::Value;
    use sha2::Sha256;
    use uuid::Uuid;

    type HmacSha256 = Hmac<Sha256>;

    /// One `forge_api_keys` row selected by the bearer-token lookup.
    type ApiKeyRow = (
        String,
        String,
        String,
        Value,
        String,
        Option<String>,
        Option<i64>,
        bool,
        Option<String>,
        Option<String>,
    );

    const TOKEN_PREFIX: &str = "forge";
    const PUBLIC_PREFIX_BYTES: usize = 8;
    const SECRET_BYTES: usize = 24;

    pub struct PgApiKeyStore {
        db: PgDatabase,
        pepper: Vec<u8>,
    }

    impl PgApiKeyStore {
        pub fn new(db: PgDatabase, pepper: impl AsRef<[u8]>) -> AuthResult<Self> {
            let pepper = pepper.as_ref().to_vec();
            if pepper.is_empty() {
                return Err(forge_auth::AuthError::Message(
                    "API key pepper must not be empty".into(),
                ));
            }
            Ok(Self { db, pepper })
        }

        fn keyed_hash(&self, secret: &str) -> Result<String, String> {
            let mut mac = HmacSha256::new_from_slice(&self.pepper).map_err(|e| e.to_string())?;
            mac.update(secret.as_bytes());
            Ok(hex_encode(&mac.finalize().into_bytes()))
        }
    }

    fn random_hex(bytes: usize) -> String {
        let mut buf = vec![0u8; bytes];
        OsRng.fill_bytes(&mut buf);
        hex_encode(&buf)
    }

    fn hex_encode(bytes: &[u8]) -> String {
        let mut out = String::with_capacity(bytes.len() * 2);
        for byte in bytes {
            use std::fmt::Write;
            let _ = write!(out, "{byte:02x}");
        }
        out
    }

    fn constant_time_eq(a: &str, b: &str) -> bool {
        if a.len() != b.len() {
            return false;
        }
        let mut diff = 0u8;
        for (x, y) in a.bytes().zip(b.bytes()) {
            diff |= x ^ y;
        }
        diff == 0
    }

    fn parse_token(raw: &str) -> Option<(String, String)> {
        let mut parts = raw.splitn(3, '_');
        let kind = parts.next()?;
        let prefix = parts.next()?;
        let secret = parts.next()?;
        if kind != TOKEN_PREFIX || prefix.is_empty() || secret.is_empty() {
            return None;
        }
        Some((prefix.to_string(), secret.to_string()))
    }

    impl ApiKeyStore for PgApiKeyStore {
        fn issue<'a>(
            &'a self,
            actor: &'a str,
            scopes: Vec<String>,
            expires_at: Option<u64>,
            tenant: TenantScope,
        ) -> ApiKeyFuture<'a, IssuedApiKey> {
            Box::pin(async move {
                let mut scopes = scopes;
                scopes.sort();
                scopes.dedup();
                let id = Uuid::new_v4().to_string();
                let prefix = random_hex(PUBLIC_PREFIX_BYTES);
                let secret = random_hex(SECRET_BYTES);
                let plaintext = format!("{TOKEN_PREFIX}_{prefix}_{secret}");
                let secret_hash = self.keyed_hash(&secret)?;
                let scopes_json = serde_json::to_value(&scopes).unwrap_or(Value::Array(vec![]));
                let now = unix_now() as i64;
                let (tenant_scope, tenant_id) = tenant_columns(&tenant);
                sqlx::query(
                    "INSERT INTO forge_api_keys
                       (id, actor, prefix, secret_hash, scopes, tenant_scope, tenant_id,
                        expires_at_unix, revoked, created_at_unix)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,FALSE,$9)",
                )
                .bind(&id)
                .bind(actor)
                .bind(&prefix)
                .bind(&secret_hash)
                .bind(scopes_json)
                .bind(tenant_scope)
                .bind(tenant_id)
                .bind(expires_at.map(|e| e as i64))
                .bind(now)
                .execute(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
                Ok(IssuedApiKey {
                    plaintext,
                    metadata: ApiKeyMetadata {
                        id,
                        actor: actor.to_string(),
                        scopes,
                        tenant,
                        tenant_product_id: None,
                        feature: None,
                        expires_at,
                        last_used_at: None,
                    },
                })
            })
        }

        fn issue_scoped<'a>(
            &'a self,
            actor: &'a str,
            scopes: Vec<String>,
            expires_at: Option<u64>,
            tenant: TenantScope,
            tenant_product_id: Option<String>,
            feature: Option<String>,
        ) -> ApiKeyFuture<'a, IssuedApiKey> {
            Box::pin(async move {
                let mut issued =
                    <Self as ApiKeyStore>::issue(self, actor, scopes, expires_at, tenant).await?;
                if tenant_product_id.is_none() && feature.is_none() {
                    return Ok(issued);
                }
                sqlx::query(
                    "UPDATE forge_api_keys SET tenant_product_id = $2, feature = $3 WHERE id = $1",
                )
                .bind(&issued.metadata.id)
                .bind(tenant_product_id.as_deref())
                .bind(feature.as_deref())
                .execute(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
                issued.metadata.tenant_product_id = tenant_product_id;
                issued.metadata.feature = feature;
                Ok(issued)
            })
        }

        fn list_for_actor<'a>(&'a self, actor: &'a str) -> ApiKeyFuture<'a, Vec<ApiKeyMetadata>> {
            Box::pin(async move {
                type ApiKeyRow = (
                    String,
                    String,
                    Value,
                    String,
                    Option<String>,
                    Option<i64>,
                    Option<i64>,
                    Option<String>,
                    Option<String>,
                );
                let rows: Vec<ApiKeyRow> = sqlx::query_as(
                    "SELECT id, actor, scopes, tenant_scope, tenant_id,
                            expires_at_unix, last_used_at_unix, tenant_product_id, feature
                         FROM forge_api_keys WHERE actor = $1 AND revoked = FALSE
                         ORDER BY created_at_unix DESC",
                )
                .bind(actor)
                .fetch_all(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
                let mut out = Vec::with_capacity(rows.len());
                for (
                    id,
                    actor,
                    scopes,
                    tenant_scope,
                    tenant_id,
                    exp,
                    last,
                    tenant_product_id,
                    feature,
                ) in rows
                {
                    out.push(ApiKeyMetadata {
                        id,
                        actor,
                        scopes: serde_json::from_value(scopes).unwrap_or_default(),
                        tenant: tenant_from_columns(tenant_scope, tenant_id)?,
                        tenant_product_id,
                        feature,
                        expires_at: exp.map(|e| e as u64),
                        last_used_at: last.map(|e| e as u64),
                    });
                }
                Ok(out)
            })
        }

        fn revoke<'a>(&'a self, id: &'a str, actor: Option<&'a str>) -> ApiKeyFuture<'a, ()> {
            Box::pin(async move {
                let res = if let Some(actor) = actor {
                    sqlx::query(
                        "UPDATE forge_api_keys SET revoked = TRUE WHERE id = $1 AND actor = $2",
                    )
                    .bind(id)
                    .bind(actor)
                    .execute(self.db.pool())
                    .await
                } else {
                    sqlx::query("UPDATE forge_api_keys SET revoked = TRUE WHERE id = $1")
                        .bind(id)
                        .execute(self.db.pool())
                        .await
                }
                .map_err(|e| e.to_string())?;
                if res.rows_affected() == 0 {
                    return Err("api key not found".into());
                }
                Ok(())
            })
        }

        fn authenticate<'a>(
            &'a self,
            raw_key: &'a str,
            required_scopes: &'a [String],
        ) -> ApiKeyFuture<'a, Result<ApiKeyMetadata, ApiKeyError>> {
            Box::pin(async move {
                let Some((prefix, secret)) = parse_token(raw_key) else {
                    return Ok(Err(ApiKeyError::InvalidCredentials));
                };
                let expected = match self.keyed_hash(&secret) {
                    Ok(h) => h,
                    Err(e) => return Ok(Err(ApiKeyError::Message(e))),
                };
                let row: Option<ApiKeyRow> = sqlx::query_as(
                    "SELECT id, actor, secret_hash, scopes, tenant_scope, tenant_id,
                            expires_at_unix, revoked, tenant_product_id, feature
                         FROM forge_api_keys WHERE prefix = $1",
                )
                .bind(&prefix)
                .fetch_optional(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
                let Some((
                    id,
                    actor,
                    hash,
                    scopes_v,
                    tenant_scope,
                    tenant_id,
                    exp,
                    revoked,
                    tenant_product_id,
                    feature,
                )) = row
                else {
                    return Ok(Err(ApiKeyError::InvalidCredentials));
                };
                if !constant_time_eq(&hash, &expected) {
                    return Ok(Err(ApiKeyError::InvalidCredentials));
                }
                if revoked {
                    return Ok(Err(ApiKeyError::Revoked));
                }
                if exp.is_some_and(|e| unix_now() >= e as u64) {
                    return Ok(Err(ApiKeyError::Expired));
                }
                let scopes: Vec<String> = serde_json::from_value(scopes_v).unwrap_or_default();
                for scope in required_scopes {
                    if !scopes.iter().any(|s| s == scope) {
                        return Ok(Err(ApiKeyError::InsufficientScope {
                            missing: scope.clone(),
                        }));
                    }
                }
                let now = unix_now() as i64;
                let _ =
                    sqlx::query("UPDATE forge_api_keys SET last_used_at_unix = $2 WHERE id = $1")
                        .bind(&id)
                        .bind(now)
                        .execute(self.db.pool())
                        .await;
                let tenant = match tenant_from_columns(tenant_scope, tenant_id) {
                    Ok(tenant) => tenant,
                    Err(error) => return Ok(Err(ApiKeyError::Message(error))),
                };
                Ok(Ok(ApiKeyMetadata {
                    id,
                    actor,
                    scopes,
                    tenant,
                    tenant_product_id,
                    feature,
                    expires_at: exp.map(|e| e as u64),
                    last_used_at: Some(unix_now()),
                }))
            })
        }
    }
}

#[cfg(feature = "postgres")]
pub use pg::PgApiKeyStore;
