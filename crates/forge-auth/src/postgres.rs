//! Postgres-backed UserDirectory / SessionStore (ADR-014).
#![cfg(feature = "postgres")]

use crate::error::{AuthError, AuthResult};
use crate::session::{SessionRecord, SessionStore, SessionStoreFuture};
use crate::user::{UserAccount, UserDirectory, UserDirectoryFuture, UserStatus};
use forge_core::AttrMap;
use forge_data_postgres::PgDatabase;
use serde_json::{json, Value as JsonValue};

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_users (
    id TEXT PRIMARY KEY,
    username TEXT NOT NULL UNIQUE,
    password TEXT NOT NULL,
    status INT NOT NULL,
    permissions JSONB NOT NULL,
    perm_version BIGINT NOT NULL,
    deleted BOOLEAN NOT NULL DEFAULT FALSE,
    attrs JSONB NOT NULL DEFAULT '{}'::jsonb
);
CREATE TABLE IF NOT EXISTS forge_sessions (
    session_id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES forge_users(id) ON DELETE CASCADE,
    permissions JSONB NOT NULL,
    perm_version BIGINT NOT NULL,
    entry_id TEXT,
    created_at_unix BIGINT NOT NULL DEFAULT 0,
    expires_at_unix BIGINT
);
CREATE INDEX IF NOT EXISTS forge_sessions_user_idx ON forge_sessions(user_id);
ALTER TABLE forge_sessions ADD COLUMN IF NOT EXISTS created_at_unix BIGINT NOT NULL DEFAULT 0;
ALTER TABLE forge_sessions ADD COLUMN IF NOT EXISTS expires_at_unix BIGINT;
"#;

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

#[derive(Clone)]
pub struct PgUserDirectory {
    db: PgDatabase,
}

impl PgUserDirectory {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }

    pub async fn ensure_schema(&self) -> AuthResult<()> {
        sqlx::raw_sql(SCHEMA_SQL)
            .execute(self.db.pool())
            .await
            .map_err(map_sqlx)?;
        Ok(())
    }

    async fn row_to_user(
        &self,
        id: String,
        username: String,
        password: String,
        status: i32,
        permissions: JsonValue,
        perm_version: i64,
        deleted: bool,
        attrs: JsonValue,
    ) -> AuthResult<UserAccount> {
        let permissions: Vec<String> =
            serde_json::from_value(permissions).map_err(|e| AuthError::Message(e.to_string()))?;
        Ok(UserAccount {
            id,
            username,
            password,
            status: status_from_i32(status),
            permissions,
            perm_version: perm_version as u64,
            deleted,
            attrs: attrs_from_json(attrs),
        })
    }
}

impl UserDirectory for PgUserDirectory {
    fn find_by_username(&self, username: &str) -> UserDirectoryFuture<'_, Option<UserAccount>> {
        let username = username.to_string();
        Box::pin(async move {
            let row = sqlx::query_as::<
                _,
                (String, String, String, i32, JsonValue, i64, bool, JsonValue),
            >(
                "SELECT id, username, password, status, permissions, perm_version, deleted, attrs
                 FROM forge_users WHERE username = $1",
            )
            .bind(&username)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            match row {
                Some((
                    id,
                    username,
                    password,
                    status,
                    permissions,
                    perm_version,
                    deleted,
                    attrs,
                )) => Ok(Some(
                    self.row_to_user(
                        id,
                        username,
                        password,
                        status,
                        permissions,
                        perm_version,
                        deleted,
                        attrs,
                    )
                    .await?,
                )),
                None => Ok(None),
            }
        })
    }

    fn find_by_id(&self, id: &str) -> UserDirectoryFuture<'_, Option<UserAccount>> {
        let id = id.to_string();
        Box::pin(async move {
            let row = sqlx::query_as::<
                _,
                (String, String, String, i32, JsonValue, i64, bool, JsonValue),
            >(
                "SELECT id, username, password, status, permissions, perm_version, deleted, attrs
                 FROM forge_users WHERE id = $1",
            )
            .bind(&id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            match row {
                Some((
                    id,
                    username,
                    password,
                    status,
                    permissions,
                    perm_version,
                    deleted,
                    attrs,
                )) => Ok(Some(
                    self.row_to_user(
                        id,
                        username,
                        password,
                        status,
                        permissions,
                        perm_version,
                        deleted,
                        attrs,
                    )
                    .await?,
                )),
                None => Ok(None),
            }
        })
    }

    fn save(&self, user: UserAccount) -> UserDirectoryFuture<'_, ()> {
        Box::pin(async move {
            let permissions = json!(user.permissions);
            let attrs = attrs_to_json(&user.attrs);
            sqlx::query(
                "INSERT INTO forge_users
                    (id, username, password, status, permissions, perm_version, deleted, attrs)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
                 ON CONFLICT (id) DO UPDATE SET
                    username = EXCLUDED.username,
                    password = EXCLUDED.password,
                    status = EXCLUDED.status,
                    permissions = EXCLUDED.permissions,
                    perm_version = EXCLUDED.perm_version,
                    deleted = EXCLUDED.deleted,
                    attrs = EXCLUDED.attrs",
            )
            .bind(&user.id)
            .bind(&user.username)
            .bind(&user.password)
            .bind(user.status as i32)
            .bind(permissions)
            .bind(user.perm_version as i64)
            .bind(user.deleted)
            .bind(attrs)
            .execute(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            Ok(())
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
        sqlx::raw_sql(SCHEMA_SQL)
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
            sqlx::query(
                "INSERT INTO forge_sessions
                    (session_id, user_id, permissions, perm_version, entry_id, created_at_unix, expires_at_unix)
                 VALUES ($1,$2,$3,$4,$5,$6,$7)
                 ON CONFLICT (session_id) DO UPDATE SET
                    user_id = EXCLUDED.user_id,
                    permissions = EXCLUDED.permissions,
                    perm_version = EXCLUDED.perm_version,
                    entry_id = EXCLUDED.entry_id,
                    created_at_unix = EXCLUDED.created_at_unix,
                    expires_at_unix = EXCLUDED.expires_at_unix",
            )
            .bind(&session.session_id)
            .bind(&session.user_id)
            .bind(permissions)
            .bind(session.perm_version as i64)
            .bind(&session.entry_id)
            .bind(session.created_at_unix as i64)
            .bind(expires)
            .execute(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            Ok(())
        })
    }

    fn get(&self, session_id: &str) -> SessionStoreFuture<'_, Option<SessionRecord>> {
        let session_id = session_id.to_string();
        Box::pin(async move {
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
                ),
            >(
                "SELECT session_id, user_id, permissions, perm_version, entry_id,
                        created_at_unix, expires_at_unix
                 FROM forge_sessions WHERE session_id = $1",
            )
            .bind(&session_id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map_sqlx)?;
            match row {
                Some((
                    session_id,
                    user_id,
                    permissions,
                    perm_version,
                    entry_id,
                    created_at_unix,
                    expires_at_unix,
                )) => {
                    let permissions: Vec<String> = serde_json::from_value(permissions)
                        .map_err(|e| AuthError::Message(e.to_string()))?;
                    let record = SessionRecord {
                        session_id,
                        user_id,
                        permissions,
                        perm_version: perm_version as u64,
                        entry_id,
                        created_at_unix: created_at_unix as u64,
                        expires_at_unix: expires_at_unix.map(|v| v as u64),
                    };
                    if record.is_expired_now() {
                        sqlx::query("DELETE FROM forge_sessions WHERE session_id = $1")
                            .bind(&record.session_id)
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
        let session_id = session_id.to_string();
        Box::pin(async move {
            sqlx::query("DELETE FROM forge_sessions WHERE session_id = $1")
                .bind(&session_id)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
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
}
