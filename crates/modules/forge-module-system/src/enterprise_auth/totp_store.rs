//! Persisted TOTP MFA accounts.

use forge_auth::TotpAccount;
#[cfg(feature = "postgres")]
use forge_auth::TotpSecret;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

pub type TotpFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

pub trait TotpStore: Send + Sync {
    fn get<'a>(&'a self, user_id: &'a str) -> TotpFuture<'a, Option<TotpAccount>>;
    /// Persist enrollment draft (`confirmed = false`).
    fn save<'a>(&'a self, user_id: &'a str, account: TotpAccount) -> TotpFuture<'a, ()>;
    /// Persist after first successful code (`confirmed = true`).
    fn confirm<'a>(&'a self, user_id: &'a str, account: TotpAccount) -> TotpFuture<'a, ()>;
    fn delete<'a>(&'a self, user_id: &'a str) -> TotpFuture<'a, ()>;
    fn is_enabled<'a>(&'a self, user_id: &'a str) -> TotpFuture<'a, bool>;
}

pub type SharedTotpStore = Arc<dyn TotpStore>;

#[derive(Clone)]
struct StoredTotp {
    account: TotpAccount,
    confirmed: bool,
}

#[derive(Default)]
pub struct MemoryTotpStore {
    inner: Mutex<HashMap<String, StoredTotp>>,
}

impl MemoryTotpStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl TotpStore for MemoryTotpStore {
    fn get<'a>(&'a self, user_id: &'a str) -> TotpFuture<'a, Option<TotpAccount>> {
        let got = self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(user_id)
            .map(|s| s.account.clone());
        Box::pin(async move { Ok(got) })
    }

    fn save<'a>(&'a self, user_id: &'a str, account: TotpAccount) -> TotpFuture<'a, ()> {
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let confirmed = map.get(user_id).map(|s| s.confirmed).unwrap_or(false);
        map.insert(
            user_id.to_string(),
            StoredTotp {
                account,
                confirmed,
            },
        );
        Box::pin(async { Ok(()) })
    }

    fn confirm<'a>(&'a self, user_id: &'a str, account: TotpAccount) -> TotpFuture<'a, ()> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).insert(
            user_id.to_string(),
            StoredTotp {
                account,
                confirmed: true,
            },
        );
        Box::pin(async { Ok(()) })
    }

    fn delete<'a>(&'a self, user_id: &'a str) -> TotpFuture<'a, ()> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(user_id);
        Box::pin(async { Ok(()) })
    }

    fn is_enabled<'a>(&'a self, user_id: &'a str) -> TotpFuture<'a, bool> {
        let en = self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(user_id)
            .map(|s| s.confirmed)
            .unwrap_or(false);
        Box::pin(async move { Ok(en) })
    }
}

#[cfg(feature = "postgres")]
mod pg {
    use super::*;
    use forge_data_postgres::PgDatabase;
    use serde_json::Value;

    pub struct PgTotpStore {
        db: PgDatabase,
    }

    impl PgTotpStore {
        pub fn new(db: PgDatabase) -> Self {
            Self { db }
        }
    }

    impl TotpStore for PgTotpStore {
        fn get<'a>(&'a self, user_id: &'a str) -> TotpFuture<'a, Option<TotpAccount>> {
            Box::pin(async move {
                let row: Option<(Vec<u8>, Option<i64>, Value)> = sqlx::query_as(
                    "SELECT totp_ciphertext, last_timestep, recovery_hashes
                     FROM forge_user_mfa WHERE user_id = $1",
                )
                .bind(user_id)
                .fetch_optional(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
                Ok(row.map(|(ct, step, hashes)| TotpAccount {
                    secret: TotpSecret { ciphertext: ct },
                    last_timestep: step.map(|s| s as u64),
                    recovery_hashes: serde_json::from_value(hashes).unwrap_or_default(),
                }))
            })
        }

        fn save<'a>(&'a self, user_id: &'a str, account: TotpAccount) -> TotpFuture<'a, ()> {
            Box::pin(async move {
                let hashes =
                    serde_json::to_value(&account.recovery_hashes).unwrap_or(Value::Array(vec![]));
                let now = forge_auth::unix_now() as i64;
                sqlx::query(
                    "INSERT INTO forge_user_mfa
                       (user_id, totp_ciphertext, last_timestep, recovery_hashes, enabled_at_unix, confirmed)
                     VALUES ($1,$2,$3,$4,$5,FALSE)
                     ON CONFLICT (user_id) DO UPDATE SET
                       totp_ciphertext = EXCLUDED.totp_ciphertext,
                       last_timestep = EXCLUDED.last_timestep,
                       recovery_hashes = EXCLUDED.recovery_hashes,
                       confirmed = FALSE",
                )
                .bind(user_id)
                .bind(&account.secret.ciphertext)
                .bind(account.last_timestep.map(|s| s as i64))
                .bind(hashes)
                .bind(now)
                .execute(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
                Ok(())
            })
        }

        fn confirm<'a>(&'a self, user_id: &'a str, account: TotpAccount) -> TotpFuture<'a, ()> {
            Box::pin(async move {
                let hashes =
                    serde_json::to_value(&account.recovery_hashes).unwrap_or(Value::Array(vec![]));
                let now = forge_auth::unix_now() as i64;
                sqlx::query(
                    "INSERT INTO forge_user_mfa
                       (user_id, totp_ciphertext, last_timestep, recovery_hashes, enabled_at_unix, confirmed)
                     VALUES ($1,$2,$3,$4,$5,TRUE)
                     ON CONFLICT (user_id) DO UPDATE SET
                       totp_ciphertext = EXCLUDED.totp_ciphertext,
                       last_timestep = EXCLUDED.last_timestep,
                       recovery_hashes = EXCLUDED.recovery_hashes,
                       enabled_at_unix = EXCLUDED.enabled_at_unix,
                       confirmed = TRUE",
                )
                .bind(user_id)
                .bind(&account.secret.ciphertext)
                .bind(account.last_timestep.map(|s| s as i64))
                .bind(hashes)
                .bind(now)
                .execute(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
                Ok(())
            })
        }

        fn delete<'a>(&'a self, user_id: &'a str) -> TotpFuture<'a, ()> {
            Box::pin(async move {
                sqlx::query("DELETE FROM forge_user_mfa WHERE user_id = $1")
                    .bind(user_id)
                    .execute(self.db.pool())
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(())
            })
        }

        fn is_enabled<'a>(&'a self, user_id: &'a str) -> TotpFuture<'a, bool> {
            Box::pin(async move {
                let row: Option<(bool,)> = sqlx::query_as(
                    "SELECT confirmed FROM forge_user_mfa WHERE user_id = $1 AND confirmed = TRUE",
                )
                .bind(user_id)
                .fetch_optional(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
                Ok(row.is_some())
            })
        }
    }
}

#[cfg(feature = "postgres")]
pub use pg::PgTotpStore;
