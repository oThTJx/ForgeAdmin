//! Durable WebAuthn public credentials.

use forge_auth::WebAuthnCredential;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

pub type WebAuthnCredFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

pub trait WebAuthnCredStore: Send + Sync {
    fn list_for_user<'a>(
        &'a self,
        user_id: &'a str,
    ) -> WebAuthnCredFuture<'a, Vec<WebAuthnCredential>>;
    fn get<'a>(&'a self, id: &'a str) -> WebAuthnCredFuture<'a, Option<WebAuthnCredential>>;
    fn save<'a>(&'a self, cred: WebAuthnCredential) -> WebAuthnCredFuture<'a, ()>;
    fn update_sign_count<'a>(&'a self, id: &'a str, count: u32) -> WebAuthnCredFuture<'a, ()>;
    fn revoke<'a>(&'a self, id: &'a str, user_id: &'a str) -> WebAuthnCredFuture<'a, ()>;
}

pub type SharedWebAuthnCreds = Arc<dyn WebAuthnCredStore>;

#[derive(Default)]
pub struct MemoryWebAuthnCredStore {
    by_id: Mutex<HashMap<String, WebAuthnCredential>>,
}

impl MemoryWebAuthnCredStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl WebAuthnCredStore for MemoryWebAuthnCredStore {
    fn list_for_user<'a>(
        &'a self,
        user_id: &'a str,
    ) -> WebAuthnCredFuture<'a, Vec<WebAuthnCredential>> {
        let list: Vec<_> = self
            .by_id
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .filter(|c| c.user_id == user_id && !c.revoked)
            .cloned()
            .collect();
        Box::pin(async move { Ok(list) })
    }

    fn get<'a>(&'a self, id: &'a str) -> WebAuthnCredFuture<'a, Option<WebAuthnCredential>> {
        let got = self
            .by_id
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned();
        Box::pin(async move { Ok(got) })
    }

    fn save<'a>(&'a self, cred: WebAuthnCredential) -> WebAuthnCredFuture<'a, ()> {
        self.by_id
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(cred.id.clone(), cred);
        Box::pin(async { Ok(()) })
    }

    fn update_sign_count<'a>(&'a self, id: &'a str, count: u32) -> WebAuthnCredFuture<'a, ()> {
        if let Some(c) = self
            .by_id
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_mut(id)
        {
            c.sign_count = count;
        }
        Box::pin(async { Ok(()) })
    }

    fn revoke<'a>(&'a self, id: &'a str, user_id: &'a str) -> WebAuthnCredFuture<'a, ()> {
        let mut map = self.by_id.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = map.get_mut(id) {
            if c.user_id == user_id {
                c.revoked = true;
            }
        }
        Box::pin(async { Ok(()) })
    }
}

#[cfg(feature = "postgres")]
mod pg {
    use super::*;
    use forge_auth::unix_now;
    use forge_data_postgres::PgDatabase;

    pub struct PgWebAuthnCredStore {
        db: PgDatabase,
    }

    impl PgWebAuthnCredStore {
        pub fn new(db: PgDatabase) -> Self {
            Self { db }
        }
    }

    impl WebAuthnCredStore for PgWebAuthnCredStore {
        fn list_for_user<'a>(
            &'a self,
            user_id: &'a str,
        ) -> WebAuthnCredFuture<'a, Vec<WebAuthnCredential>> {
            Box::pin(async move {
                let rows: Vec<(String, String, Vec<u8>, i64, String, bool)> = sqlx::query_as(
                    "SELECT id, user_id, public_key, sign_count, origin, revoked
                     FROM forge_webauthn_credentials
                     WHERE user_id = $1 AND revoked = FALSE",
                )
                .bind(user_id)
                .fetch_all(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
                Ok(rows
                    .into_iter()
                    .map(|(id, uid, pk, sc, origin, revoked)| WebAuthnCredential {
                        id,
                        user_id: uid,
                        public_key: pk,
                        sign_count: sc as u32,
                        origin,
                        revoked,
                    })
                    .collect())
            })
        }

        fn get<'a>(&'a self, id: &'a str) -> WebAuthnCredFuture<'a, Option<WebAuthnCredential>> {
            Box::pin(async move {
                let row: Option<(String, String, Vec<u8>, i64, String, bool)> = sqlx::query_as(
                    "SELECT id, user_id, public_key, sign_count, origin, revoked
                     FROM forge_webauthn_credentials WHERE id = $1",
                )
                .bind(id)
                .fetch_optional(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
                Ok(
                    row.map(|(id, uid, pk, sc, origin, revoked)| WebAuthnCredential {
                        id,
                        user_id: uid,
                        public_key: pk,
                        sign_count: sc as u32,
                        origin,
                        revoked,
                    }),
                )
            })
        }

        fn save<'a>(&'a self, cred: WebAuthnCredential) -> WebAuthnCredFuture<'a, ()> {
            Box::pin(async move {
                let now = unix_now() as i64;
                sqlx::query(
                    "INSERT INTO forge_webauthn_credentials
                       (id, user_id, public_key, sign_count, origin, revoked, created_at_unix)
                     VALUES ($1,$2,$3,$4,$5,$6,$7)
                     ON CONFLICT (id) DO UPDATE SET
                       public_key = EXCLUDED.public_key,
                       sign_count = EXCLUDED.sign_count,
                       origin = EXCLUDED.origin,
                       revoked = EXCLUDED.revoked",
                )
                .bind(&cred.id)
                .bind(&cred.user_id)
                .bind(&cred.public_key)
                .bind(cred.sign_count as i64)
                .bind(&cred.origin)
                .bind(cred.revoked)
                .bind(now)
                .execute(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
                Ok(())
            })
        }

        fn update_sign_count<'a>(&'a self, id: &'a str, count: u32) -> WebAuthnCredFuture<'a, ()> {
            Box::pin(async move {
                sqlx::query("UPDATE forge_webauthn_credentials SET sign_count = $2 WHERE id = $1")
                    .bind(id)
                    .bind(count as i64)
                    .execute(self.db.pool())
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(())
            })
        }

        fn revoke<'a>(&'a self, id: &'a str, user_id: &'a str) -> WebAuthnCredFuture<'a, ()> {
            Box::pin(async move {
                let res = sqlx::query(
                    "UPDATE forge_webauthn_credentials SET revoked = TRUE
                     WHERE id = $1 AND user_id = $2",
                )
                .bind(id)
                .bind(user_id)
                .execute(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
                if res.rows_affected() == 0 {
                    return Err("credential not found".into());
                }
                Ok(())
            })
        }
    }
}

#[cfg(feature = "postgres")]
pub use pg::PgWebAuthnCredStore;
