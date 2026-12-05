//! Single-use MFA pending tickets after password ok (TTL ≤ 5m).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

pub const MFA_PENDING_TTL_SECS: u64 = 5 * 60;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MfaPendingTicket {
    pub token: String,
    pub user_id: String,
    pub client_ip: Option<String>,
    pub factors: Vec<String>,
    pub expires_at_unix: u64,
}

pub type MfaPendingFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

pub trait MfaPendingStore: Send + Sync {
    fn save<'a>(&'a self, ticket: MfaPendingTicket) -> MfaPendingFuture<'a, ()>;
    /// Consume (single use). None when missing/expired.
    fn consume<'a>(
        &'a self,
        token: &'a str,
        now: u64,
        client_ip: Option<&'a str>,
    ) -> MfaPendingFuture<'a, Option<MfaPendingTicket>>;
}

pub type SharedMfaPending = Arc<dyn MfaPendingStore>;

#[derive(Default)]
pub struct MemoryMfaPendingStore {
    inner: Mutex<HashMap<String, MfaPendingTicket>>,
}

impl MemoryMfaPendingStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl MfaPendingStore for MemoryMfaPendingStore {
    fn save<'a>(&'a self, ticket: MfaPendingTicket) -> MfaPendingFuture<'a, ()> {
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let now = ticket.expires_at_unix.saturating_sub(MFA_PENDING_TTL_SECS);
        map.retain(|_, t| t.expires_at_unix >= now);
        map.insert(ticket.token.clone(), ticket);
        Box::pin(async { Ok(()) })
    }

    fn consume<'a>(
        &'a self,
        token: &'a str,
        now: u64,
        client_ip: Option<&'a str>,
    ) -> MfaPendingFuture<'a, Option<MfaPendingTicket>> {
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ticket) = map.remove(token) else {
            return Box::pin(async { Ok(None) });
        };
        if ticket.expires_at_unix < now {
            return Box::pin(async { Ok(None) });
        }
        if let (Some(expected), Some(got)) = (ticket.client_ip.as_deref(), client_ip) {
            if expected != got {
                return Box::pin(async { Ok(None) });
            }
        }
        Box::pin(async move { Ok(Some(ticket)) })
    }
}

#[cfg(feature = "postgres")]
mod pg {
    use super::*;
    use forge_data_postgres::PgDatabase;
    use serde_json::Value;

    pub struct PgMfaPendingStore {
        db: PgDatabase,
    }

    impl PgMfaPendingStore {
        pub fn new(db: PgDatabase) -> Self {
            Self { db }
        }
    }

    impl MfaPendingStore for PgMfaPendingStore {
        fn save<'a>(&'a self, ticket: MfaPendingTicket) -> MfaPendingFuture<'a, ()> {
            Box::pin(async move {
                let factors = serde_json::to_value(&ticket.factors).unwrap_or(Value::Array(vec![]));
                sqlx::query(
                    "INSERT INTO forge_mfa_pending (token, user_id, client_ip, factors, expires_at_unix)
                     VALUES ($1,$2,$3,$4,$5)
                     ON CONFLICT (token) DO UPDATE SET
                       user_id = EXCLUDED.user_id,
                       client_ip = EXCLUDED.client_ip,
                       factors = EXCLUDED.factors,
                       expires_at_unix = EXCLUDED.expires_at_unix",
                )
                .bind(&ticket.token)
                .bind(&ticket.user_id)
                .bind(&ticket.client_ip)
                .bind(factors)
                .bind(ticket.expires_at_unix as i64)
                .execute(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
                Ok(())
            })
        }

        fn consume<'a>(
            &'a self,
            token: &'a str,
            now: u64,
            client_ip: Option<&'a str>,
        ) -> MfaPendingFuture<'a, Option<MfaPendingTicket>> {
            Box::pin(async move {
                let row: Option<(String, String, Option<String>, Value, i64)> = sqlx::query_as(
                    "DELETE FROM forge_mfa_pending
                     WHERE token = $1 AND expires_at_unix >= $2
                     RETURNING token, user_id, client_ip, factors, expires_at_unix",
                )
                .bind(token)
                .bind(now as i64)
                .fetch_optional(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
                let Some((tok, user_id, stored_ip, factors, exp)) = row else {
                    return Ok(None);
                };
                if let (Some(expected), Some(got)) = (stored_ip.as_deref(), client_ip) {
                    if expected != got {
                        return Ok(None);
                    }
                }
                let factors: Vec<String> =
                    serde_json::from_value(factors).unwrap_or_default();
                Ok(Some(MfaPendingTicket {
                    token: tok,
                    user_id,
                    client_ip: stored_ip,
                    factors,
                    expires_at_unix: exp as u64,
                }))
            })
        }
    }
}

#[cfg(feature = "postgres")]
pub use pg::PgMfaPendingStore;
