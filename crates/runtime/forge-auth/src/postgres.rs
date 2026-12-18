//! Postgres-backed UserDirectory / SessionStore (ADR-014).
#![cfg(feature = "postgres")]

use crate::error::{AuthError, AuthResult};
use crate::session::{
    IdentityDomain, SessionRecord, SessionScope, SessionStore, SessionStoreFuture, TenantBinding,
};
use crate::user::{UserAccount, UserDirectory, UserDirectoryFuture, UserStatus};
use forge_data_postgres::PgDatabase;
use forge_kernel::core::AttrMap;
use serde_json::{json, Value as JsonValue};

pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_users (
    id TEXT PRIMARY KEY,
    username TEXT NOT NULL UNIQUE,
    email TEXT,
    password TEXT NOT NULL,
    status INT NOT NULL,
    permissions JSONB NOT NULL,
    perm_version BIGINT NOT NULL,
    deleted BOOLEAN NOT NULL DEFAULT FALSE,
    attrs JSONB NOT NULL DEFAULT '{}'::jsonb,
    allowed_entries JSONB NOT NULL DEFAULT '[]'::jsonb,
    locale TEXT NOT NULL DEFAULT 'zh-CN',
    is_super_admin BOOLEAN NOT NULL DEFAULT FALSE
);
CREATE TABLE IF NOT EXISTS forge_sessions (
    session_id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES forge_users(id) ON DELETE CASCADE,
    perm_version BIGINT NOT NULL,
    entry_id TEXT,
    created_at_unix BIGINT NOT NULL DEFAULT 0,
    expires_at_unix BIGINT,
    binding_kind TEXT NOT NULL DEFAULT 'tenant',
    tenant_id TEXT,
    scope TEXT NOT NULL DEFAULT 'tenant_base',
    identity_domain TEXT NOT NULL DEFAULT 'tenant',
    product_id TEXT,
    tenant_product_id TEXT,
    mfa_verified BOOLEAN NOT NULL DEFAULT FALSE,
    CONSTRAINT forge_sessions_binding_check CHECK (
        (binding_kind = 'tenant' AND tenant_id IS NOT NULL AND tenant_id <> '')
        OR (binding_kind = 'global' AND tenant_id IS NULL)
    ),
    CONSTRAINT forge_sessions_scope_check CHECK (
        scope IN ('control', 'tenant_base', 'product')
    ),
    CONSTRAINT forge_sessions_identity_domain_check CHECK (
        identity_domain IN ('deployment', 'tenant')
    ),
    CONSTRAINT forge_sessions_shell_check CHECK (
        (scope = 'control' AND identity_domain = 'deployment' AND binding_kind = 'global' AND product_id IS NULL AND tenant_product_id IS NULL)
        OR (scope = 'tenant_base' AND identity_domain = 'tenant' AND binding_kind = 'tenant' AND product_id IS NULL AND tenant_product_id IS NULL)
        OR (scope = 'product' AND identity_domain = 'tenant' AND binding_kind = 'tenant' AND product_id IS NOT NULL AND product_id <> '' AND tenant_product_id IS NOT NULL AND tenant_product_id <> '')
    )
);
CREATE INDEX IF NOT EXISTS forge_sessions_user_idx ON forge_sessions(user_id);
CREATE UNIQUE INDEX IF NOT EXISTS forge_users_email_uniq ON forge_users(email) WHERE email IS NOT NULL;
"#;

type UserRow = (
    String,
    String,
    String,
    i32,
    JsonValue,
    i64,
    bool,
    JsonValue,
    JsonValue,
    String,
    bool,
);

fn attrs_to_json(attrs: &AttrMap) -> JsonValue {
    let mut map = serde_json::Map::new();
    for (k, v) in attrs.iter() {
        map.insert(k.to_string(), JsonValue::String(v.to_string()));
    }
    JsonValue::Object(map)
}

fn attrs_from_json(value: JsonValue) -> AttrMap {
    let mut attrs = AttrMap::new();
    if let Some(obj) = value.as_object() {
        for (k, v) in obj {
            if let Some(s) = v.as_str() {
                attrs.insert(k.clone(), s.to_string());
            } else {
                attrs.insert(k.clone(), v.to_string());
            }
        }
    }
    attrs
}

fn status_from_i32(v: i32) -> UserStatus {
    match v {
        1 => UserStatus::Disabled,
        _ => UserStatus::Active,
    }
}

fn map_sqlx(err: sqlx::Error) -> AuthError {
    if let Some(db) = err.as_database_error() {
        if db.code().as_deref() == Some("23505") {
            let constraint = db.constraint().unwrap_or_default();
            if constraint.contains("email") {
                return AuthError::BadRequest("user.email_conflict");
            }
            return AuthError::BadRequest("user.identity_conflict");
        }
    }
    AuthError::Message(err.to_string())
}

use crate::session::hash_session_token as hash_session;

#[derive(Clone)]
pub struct PgUserDirectory {
    db: PgDatabase,
}

impl PgUserDirectory {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }

    pub async fn ensure_schema(&self) -> AuthResult<()> {
        sqlx::raw_sql(sqlx::AssertSqlSafe(SCHEMA_SQL))
            .execute(self.db.pool())
            .await
            .map_err(map_sqlx)?;
        Ok(())
    }

    fn row_to_user(row: UserRow) -> AuthResult<UserAccount> {
        let (
            id,
            username,
            password,
            status,
            permissions,
            perm_version,
            deleted,
            attrs,
            entries,
            locale,
            is_super_admin,
        ) = row;
        let permissions: Vec<String> =
            serde_json::from_value(permissions).map_err(|e| AuthError::Message(e.to_string()))?;
        let allowed_entries: Vec<String> =
            serde_json::from_value(entries).map_err(|e| AuthError::Message(e.to_string()))?;
        Ok(UserAccount {
            id,
            username,
            password,
            status: status_from_i32(status),
            permissions,
            perm_version: perm_version as u64,
            deleted,
            attrs: attrs_from_json(attrs),
            allowed_entries,
            locale,
            is_super_admin,
        })
    }
}

impl UserDirectory for PgUserDirectory {
    fn find_by_username(&self, username: &str) -> UserDirectoryFuture<'_, Option<UserAccount>> {
        let username = username.to_string();
        Box::pin(async move {
            let row = sqlx::query_as::<_, UserRow>(
                "SELECT id, username, password, status, permissions, perm_version, deleted, attrs,
                        allowed_entries, locale, is_super_admin
                 FROM forge_users WHERE username = $1",
            )
            .bind(&username)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            match row {
                Some(r) => Ok(Some(Self::row_to_user(r)?)),
                None => Ok(None),
            }
        })
    }

    fn find_by_id(&self, id: &str) -> UserDirectoryFuture<'_, Option<UserAccount>> {
        let id = id.to_string();
        Box::pin(async move {
            let row = sqlx::query_as::<_, UserRow>(
                "SELECT id, username, password, status, permissions, perm_version, deleted, attrs,
                        allowed_entries, locale, is_super_admin
                 FROM forge_users WHERE id = $1",
            )
            .bind(&id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            match row {
                Some(r) => Ok(Some(Self::row_to_user(r)?)),
                None => Ok(None),
            }
        })
    }

    fn find_by_email(&self, email: &str) -> UserDirectoryFuture<'_, Option<UserAccount>> {
        let needle = email.trim().to_lowercase();
        Box::pin(async move {
            let rows = sqlx::query_as::<_, UserRow>(
                "SELECT id, username, password, status, permissions, perm_version, deleted, attrs,
                        allowed_entries, locale, is_super_admin
                 FROM forge_users
                 WHERE email = $1 OR lower(trim(coalesce(attrs->>'email', ''))) = $1
                 ORDER BY deleted ASC, username ASC
                 LIMIT 2",
            )
            .bind(&needle)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            if rows.len() > 1 {
                return Err(AuthError::Forbidden("identifier_ambiguous"));
            }
            match rows.into_iter().next() {
                Some(r) => Ok(Some(Self::row_to_user(r)?)),
                None => Ok(None),
            }
        })
    }

    fn save(&self, user: UserAccount) -> UserDirectoryFuture<'_, ()> {
        Box::pin(async move {
            let permissions = json!(user.permissions);
            let attrs = attrs_to_json(&user.attrs);
            let allowed_entries = json!(user.allowed_entries);
            sqlx::query(
                "INSERT INTO forge_users
                    (id, username, email, password, status, permissions, perm_version, deleted, attrs,
                     allowed_entries, locale, is_super_admin)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)
                 ON CONFLICT (id) DO UPDATE SET
                    username = EXCLUDED.username,
                    email = EXCLUDED.email,
                    password = EXCLUDED.password,
                    status = EXCLUDED.status,
                    permissions = EXCLUDED.permissions,
                    perm_version = EXCLUDED.perm_version,
                    deleted = EXCLUDED.deleted,
                    attrs = EXCLUDED.attrs,
                    allowed_entries = EXCLUDED.allowed_entries,
                    locale = EXCLUDED.locale,
                    is_super_admin = EXCLUDED.is_super_admin",
            )
            .bind(&user.id)
            .bind(&user.username)
            .bind(
                user.attrs
                    .get("email")
                    .map(|v| v.trim().to_lowercase())
                    .filter(|v| !v.is_empty()),
            )
            .bind(&user.password)
            .bind(user.status as i32)
            .bind(permissions)
            .bind(user.perm_version as i64)
            .bind(user.deleted)
            .bind(attrs)
            .bind(allowed_entries)
            .bind(&user.locale)
            .bind(user.is_super_admin)
            .execute(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            Ok(())
        })
    }

    fn list(&self) -> UserDirectoryFuture<'_, Vec<UserAccount>> {
        Box::pin(async move {
            let rows = sqlx::query_as::<_, UserRow>(
                "SELECT id, username, password, status, permissions, perm_version, deleted, attrs,
                        allowed_entries, locale, is_super_admin
                 FROM forge_users WHERE deleted = false ORDER BY username",
            )
            .fetch_all(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            let mut out = Vec::with_capacity(rows.len());
            for r in rows {
                out.push(Self::row_to_user(r)?);
            }
            Ok(out)
        })
    }

    fn list_page(
        &self,
        query: Option<String>,
        offset: u64,
        limit: u64,
    ) -> UserDirectoryFuture<'_, (Vec<UserAccount>, u64)> {
        Box::pin(async move {
            let needle = query.unwrap_or_default().trim().to_string();
            let (count,): (i64,) = sqlx::query_as(
                "SELECT COUNT(*) FROM forge_users
                 WHERE deleted = false
                   AND ($1 = '' OR strpos(lower(username), lower($1)) > 0)",
            )
            .bind(&needle)
            .fetch_one(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            let rows = sqlx::query_as::<_, UserRow>(
                "SELECT id, username, password, status, permissions, perm_version, deleted, attrs,
                        allowed_entries, locale, is_super_admin
                 FROM forge_users
                 WHERE deleted = false
                   AND ($3 = '' OR strpos(lower(username), lower($3)) > 0)
                 ORDER BY username LIMIT $1 OFFSET $2",
            )
            .bind(limit as i64)
            .bind(offset as i64)
            .bind(&needle)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            let mut out = Vec::with_capacity(rows.len());
            for r in rows {
                out.push(Self::row_to_user(r)?);
            }
            Ok((out, count as u64))
        })
    }
}

#[derive(Clone)]
pub struct PgSessionStore {
    db: PgDatabase,
}

impl PgSessionStore {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }

    pub async fn ensure_schema(&self) -> AuthResult<()> {
        sqlx::raw_sql(sqlx::AssertSqlSafe(SCHEMA_SQL))
            .execute(self.db.pool())
            .await
            .map_err(map_sqlx)?;
        Ok(())
    }
}

impl SessionStore for PgSessionStore {
    fn create(&self, session: SessionRecord) -> SessionStoreFuture<'_, ()> {
        Box::pin(async move {
            session
                .validate()
                .map_err(|e| AuthError::Message(format!("invalid session: {e}")))?;
            let expires = session.expires_at_unix.map(|v| v as i64);
            // At rest we store only a SHA-256 digest of the bearer token.
            let stored_id = hash_session(&session.session_id);
            let binding_kind = session.tenant.binding_kind();
            let tenant_id = session.tenant.as_tenant_id().map(str::to_string);
            sqlx::query(
                "INSERT INTO forge_sessions
                    (session_id, user_id, perm_version, entry_id, created_at_unix,
                     expires_at_unix, binding_kind, tenant_id, scope, identity_domain, product_id,
                     tenant_product_id, mfa_verified)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)
                 ON CONFLICT (session_id) DO UPDATE SET
                    user_id = EXCLUDED.user_id,
                    perm_version = EXCLUDED.perm_version,
                    entry_id = EXCLUDED.entry_id,
                    created_at_unix = EXCLUDED.created_at_unix,
                    expires_at_unix = EXCLUDED.expires_at_unix,
                    binding_kind = EXCLUDED.binding_kind,
                    tenant_id = EXCLUDED.tenant_id,
                    scope = EXCLUDED.scope,
                    identity_domain = EXCLUDED.identity_domain,
                    product_id = EXCLUDED.product_id,
                    tenant_product_id = EXCLUDED.tenant_product_id,
                    mfa_verified = EXCLUDED.mfa_verified",
            )
            .bind(&stored_id)
            .bind(&session.user_id)
            .bind(session.perm_version as i64)
            .bind(&session.entry_id)
            .bind(session.created_at_unix as i64)
            .bind(expires)
            .bind(binding_kind)
            .bind(tenant_id)
            .bind(session.scope.as_str())
            .bind(session.identity_domain.as_str())
            .bind(&session.product_id)
            .bind(&session.tenant_product_id)
            .bind(session.mfa_verified)
            .execute(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            Ok(())
        })
    }

    fn get(&self, session_id: &str) -> SessionStoreFuture<'_, Option<SessionRecord>> {
        let token = session_id.to_string();
        Box::pin(async move {
            let stored_id = hash_session(&token);
            let row = sqlx::query_as::<
                _,
                (
                    String,
                    String,
                    i64,
                    Option<String>,
                    i64,
                    Option<i64>,
                    String,
                    Option<String>,
                    String,
                    String,
                    Option<String>,
                    Option<String>,
                    bool,
                ),
            >(
                "SELECT session_id, user_id, perm_version, entry_id,
                        created_at_unix, expires_at_unix, binding_kind, tenant_id,
                        scope, identity_domain, product_id, tenant_product_id, mfa_verified
                 FROM forge_sessions WHERE session_id = $1",
            )
            .bind(&stored_id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            match row {
                Some((
                    _stored_id,
                    user_id,
                    perm_version,
                    entry_id,
                    created_at_unix,
                    expires_at_unix,
                    binding_kind,
                    tenant_id,
                    scope,
                    identity_domain,
                    product_id,
                    tenant_product_id,
                    mfa_verified,
                )) => {
                    let record = map_session_row(
                        // Return the caller's raw token, never the stored digest.
                        token,
                        user_id,
                        perm_version,
                        entry_id,
                        created_at_unix,
                        expires_at_unix,
                        SessionScopeFacts {
                            binding_kind: &binding_kind,
                            tenant_id: tenant_id.as_deref(),
                            scope: &scope,
                            identity_domain: &identity_domain,
                            product_id,
                            tenant_product_id,
                        },
                        mfa_verified,
                    )?;

                    if record.is_expired_now() {
                        sqlx::query("DELETE FROM forge_sessions WHERE session_id = $1")
                            .bind(&stored_id)
                            .execute(self.db.pool())
                            .await
                            .map_err(map_sqlx)?;
                        return Ok(None);
                    }
                    Ok(Some(record))
                }
                None => Ok(None),
            }
        })
    }

    fn delete(&self, session_id: &str) -> SessionStoreFuture<'_, ()> {
        let token = session_id.to_string();
        Box::pin(async move {
            let hashed = hash_session(&token);
            // Accept raw bearer token (hash) or listed opaque kick id (stored digest).
            let res =
                sqlx::query("DELETE FROM forge_sessions WHERE session_id = $1 OR session_id = $2")
                    .bind(&hashed)
                    .bind(&token)
                    .execute(self.db.pool())
                    .await
                    .map_err(map_sqlx)?;
            let _ = res;
            Ok(())
        })
    }

    fn revoke_user(&self, user_id: &str) -> SessionStoreFuture<'_, usize> {
        let user_id = user_id.to_string();
        Box::pin(async move {
            let result = sqlx::query("DELETE FROM forge_sessions WHERE user_id = $1")
                .bind(&user_id)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
            Ok(result.rows_affected() as usize)
        })
    }

    fn revoke_user_except(
        &self,
        user_id: &str,
        keep_session_id: Option<&str>,
    ) -> SessionStoreFuture<'_, usize> {
        let user_id = user_id.to_string();
        let keep = keep_session_id.map(|raw| {
            let hashed = hash_session(raw);
            (hashed, raw.to_string())
        });
        Box::pin(async move {
            let result = match keep {
                None => {
                    sqlx::query("DELETE FROM forge_sessions WHERE user_id = $1")
                        .bind(&user_id)
                        .execute(self.db.pool())
                        .await
                }
                Some((hashed, raw)) => {
                    sqlx::query(
                        "DELETE FROM forge_sessions
                         WHERE user_id = $1
                           AND session_id <> $2
                           AND session_id <> $3",
                    )
                    .bind(&user_id)
                    .bind(&hashed)
                    .bind(&raw)
                    .execute(self.db.pool())
                    .await
                }
            }
            .map_err(map_sqlx)?;
            Ok(result.rows_affected() as usize)
        })
    }

    fn list_sessions(&self) -> SessionStoreFuture<'_, Vec<SessionRecord>> {
        Box::pin(async move {
            let now = crate::session::unix_now() as i64;
            let rows = sqlx::query_as::<
                _,
                (
                    String,
                    String,
                    i64,
                    Option<String>,
                    i64,
                    Option<i64>,
                    String,
                    Option<String>,
                    String,
                    String,
                    Option<String>,
                    Option<String>,
                    bool,
                ),
            >(
                "SELECT session_id, user_id, perm_version, entry_id,
                        created_at_unix, expires_at_unix, binding_kind, tenant_id,
                        scope, identity_domain, product_id, tenant_product_id, mfa_verified
                 FROM forge_sessions
                 WHERE expires_at_unix IS NULL OR expires_at_unix > $1
                 ORDER BY created_at_unix DESC",
            )
            .bind(now)
            .fetch_all(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            let mut out = Vec::with_capacity(rows.len());
            for (
                stored_id,
                user_id,
                perm_version,
                entry_id,
                created_at_unix,
                expires_at_unix,
                binding_kind,
                tenant_id,
                scope,
                identity_domain,
                product_id,
                tenant_product_id,
                mfa_verified,
            ) in rows
            {
                out.push(map_session_row(
                    // Opaque kick handle (digest); delete() accepts it directly.
                    stored_id,
                    user_id,
                    perm_version,
                    entry_id,
                    created_at_unix,
                    expires_at_unix,
                    SessionScopeFacts {
                        binding_kind: &binding_kind,
                        tenant_id: tenant_id.as_deref(),
                        scope: &scope,
                        identity_domain: &identity_domain,
                        product_id,
                        tenant_product_id,
                    },
                    mfa_verified,
                )?);
            }
            Ok(out)
        })
    }
}

/// Tenancy and identity-scope facts read from one `forge_sessions` row.
struct SessionScopeFacts<'a> {
    binding_kind: &'a str,
    tenant_id: Option<&'a str>,
    scope: &'a str,
    identity_domain: &'a str,
    product_id: Option<String>,
    tenant_product_id: Option<String>,
}

fn map_session_row(
    session_id: String,
    user_id: String,
    perm_version: i64,
    entry_id: Option<String>,
    created_at_unix: i64,
    expires_at_unix: Option<i64>,
    facts: SessionScopeFacts<'_>,
    mfa_verified: bool,
) -> AuthResult<SessionRecord> {
    let SessionScopeFacts {
        binding_kind,
        tenant_id,
        scope,
        identity_domain,
        product_id,
        tenant_product_id,
    } = facts;
    let tenant = TenantBinding::from_parts(binding_kind, tenant_id).map_err(AuthError::Message)?;
    let scope = SessionScope::parse(scope)
        .ok_or_else(|| AuthError::Message(format!("unknown session scope `{scope}`")))?;
    let identity_domain = IdentityDomain::parse(identity_domain).ok_or_else(|| {
        AuthError::Message(format!(
            "unknown session identity_domain `{identity_domain}`"
        ))
    })?;
    let record = SessionRecord {
        session_id,
        user_id,
        perm_version: perm_version as u64,
        entry_id,
        created_at_unix: created_at_unix as u64,
        expires_at_unix: expires_at_unix.map(|v| v as u64),
        tenant,
        scope,
        identity_domain,
        product_id,
        tenant_product_id,
        permissions: Vec::new(),
        mfa_verified,
        impersonation: None,
    };
    record
        .validate()
        .map_err(|e| AuthError::Message(format!("corrupt session row: {e}")))?;
    Ok(record)
}

#[cfg(test)]
mod tests {
    use crate::session::hash_session_token;

    #[test]
    fn session_tokens_are_hashed_at_rest() {
        let hash = hash_session_token("bearer-token");
        assert_ne!(hash, "bearer-token");
        assert_eq!(hash.len(), 64);
        assert_eq!(hash, hash_session_token("bearer-token"));
        assert_ne!(hash, hash_session_token("other-token"));
    }
}
