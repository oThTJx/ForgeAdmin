//! Postgres-backed UserDirectory / SessionStore (ADR-014).
#![cfg(feature = "postgres")]

use crate::error::{AuthError, AuthResult};
use crate::session::{SessionRecord, SessionStore, SessionStoreFuture, TenantBinding};
use crate::user::{UserAccount, UserDirectory, UserDirectoryFuture, UserStatus};
use forge_data_postgres::PgDatabase;
use forge_kernel::core::AttrMap;
use serde_json::{json, Value as JsonValue};

pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_users (
    id TEXT PRIMARY KEY,
    username TEXT NOT NULL UNIQUE,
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
    permissions JSONB NOT NULL,
    perm_version BIGINT NOT NULL,
    entry_id TEXT,
    created_at_unix BIGINT NOT NULL DEFAULT 0,
    expires_at_unix BIGINT,
    binding_kind TEXT NOT NULL DEFAULT 'tenant',
    tenant_id TEXT,
    app_key TEXT,
    product_id TEXT,
    CONSTRAINT forge_sessions_binding_check CHECK (
        (binding_kind = 'tenant' AND tenant_id IS NOT NULL AND tenant_id <> '')
        OR (binding_kind = 'global' AND tenant_id IS NULL)
    )
);
CREATE INDEX IF NOT EXISTS forge_sessions_user_idx ON forge_sessions(user_id);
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

    fn save(&self, user: UserAccount) -> UserDirectoryFuture<'_, ()> {
        Box::pin(async move {
            let permissions = json!(user.permissions);
            let attrs = attrs_to_json(&user.attrs);
            let allowed_entries = json!(user.allowed_entries);
            sqlx::query(
                "INSERT INTO forge_users
                    (id, username, password, status, permissions, perm_version, deleted, attrs,
                     allowed_entries, locale, is_super_admin)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)
                 ON CONFLICT (id) DO UPDATE SET
                    username = EXCLUDED.username,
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
            let permissions = json!(session.permissions);
            let expires = session.expires_at_unix.map(|v| v as i64);
            // At rest we store only a SHA-256 digest of the bearer token.
            let stored_id = hash_session(&session.session_id);
            let binding_kind = session.tenant.binding_kind();
            let tenant_id = session.tenant.as_tenant_id().map(str::to_string);
            sqlx::query(
                "INSERT INTO forge_sessions
                    (session_id, user_id, permissions, perm_version, entry_id, created_at_unix,
                     expires_at_unix, binding_kind, tenant_id, app_key, product_id)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)
                 ON CONFLICT (session_id) DO UPDATE SET
                    user_id = EXCLUDED.user_id,
                    permissions = EXCLUDED.permissions,
                    perm_version = EXCLUDED.perm_version,
                    entry_id = EXCLUDED.entry_id,
                    created_at_unix = EXCLUDED.created_at_unix,
                    expires_at_unix = EXCLUDED.expires_at_unix,
                    binding_kind = EXCLUDED.binding_kind,
                    tenant_id = EXCLUDED.tenant_id,
                    app_key = EXCLUDED.app_key,
                    product_id = EXCLUDED.product_id",
            )
            .bind(&stored_id)
            .bind(&session.user_id)
            .bind(permissions)
            .bind(session.perm_version as i64)
            .bind(&session.entry_id)
            .bind(session.created_at_unix as i64)
            .bind(expires)
            .bind(binding_kind)
            .bind(tenant_id)
            .bind(&session.app_key)
            .bind(&session.product_id)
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
                    JsonValue,
                    i64,
                    Option<String>,
                    i64,
                    Option<i64>,
                    String,
                    Option<String>,
                    Option<String>,
                    Option<String>,
                ),
            >(
                "SELECT session_id, user_id, permissions, perm_version, entry_id,
                        created_at_unix, expires_at_unix, binding_kind, tenant_id, app_key, product_id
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
                    permissions,
                    perm_version,
                    entry_id,
                    created_at_unix,
                    expires_at_unix,
                    binding_kind,
                    tenant_id,
                    app_key,
                    product_id,
                )) => {
                    let permissions: Vec<String> = serde_json::from_value(permissions)
                        .map_err(|e| AuthError::Message(e.to_string()))?;
                    let tenant = TenantBinding::from_parts(
                        &binding_kind,
                        tenant_id.as_deref(),
                    )
                    .map_err(AuthError::Message)?;
                    let record = SessionRecord {
                        // Return the caller's raw token, never the stored digest.
                        session_id: token,
                        user_id,
                        permissions,
                        perm_version: perm_version as u64,
                        entry_id,
                        created_at_unix: created_at_unix as u64,
                        expires_at_unix: expires_at_unix.map(|v| v as u64),
                        tenant,
                        app_key,
                        product_id,
                    };

                    if record.is_expired_now() {
                        sqlx::query("DELETE FROM forge_sessions WHERE session_id = ")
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
                    JsonValue,
                    i64,
                    Option<String>,
                    i64,
                    Option<i64>,
                    String,
                    Option<String>,
                    Option<String>,
                    Option<String>,
                ),
            >(
                "SELECT session_id, user_id, permissions, perm_version, entry_id,
                        created_at_unix, expires_at_unix, binding_kind, tenant_id, app_key, product_id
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
                permissions,
                perm_version,
                entry_id,
                created_at_unix,
                expires_at_unix,
                binding_kind,
                tenant_id,
                app_key,
                product_id,
            ) in rows
            {
                let permissions: Vec<String> = serde_json::from_value(permissions)
                    .map_err(|e| AuthError::Message(e.to_string()))?;
                let tenant = TenantBinding::from_parts(&binding_kind, tenant_id.as_deref())
                    .map_err(AuthError::Message)?;
                out.push(SessionRecord {
                    // Opaque kick handle (digest); delete() accepts it directly.
                    session_id: stored_id,
                    user_id,
                    permissions,
                    perm_version: perm_version as u64,
                    entry_id,
                    created_at_unix: created_at_unix as u64,
                    expires_at_unix: expires_at_unix.map(|v| v as u64),
                    tenant,
                    app_key,
                    product_id,
                });
            }
            Ok(out)
        })
    }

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
