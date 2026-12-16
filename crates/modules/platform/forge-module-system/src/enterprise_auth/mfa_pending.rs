//! Single-use MFA pending tickets after password ok (TTL ≤ 5m).

use std::collections::HashMap;
use std::sync::Mutex;

pub use forge_module_system_api::{
    MfaPendingFuture, MfaPendingStore, MfaPendingTicket, SharedMfaPending, MFA_PENDING_TTL_SECS,
};

fn ticket_usable(ticket: &MfaPendingTicket, now: u64, client_ip: Option<&str>) -> bool {
    if ticket.expires_at_unix < now {
        return false;
    }
    if let (Some(expected), Some(got)) = (ticket.client_ip.as_deref(), client_ip) {
        if expected != got {
            return false;
        }
    }
    true
}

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

    fn peek<'a>(
        &'a self,
        token: &'a str,
        now: u64,
        client_ip: Option<&'a str>,
    ) -> MfaPendingFuture<'a, Option<MfaPendingTicket>> {
        let map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let ticket = map
            .get(token)
            .filter(|t| ticket_usable(t, now, client_ip))
            .cloned();
        Box::pin(async move { Ok(ticket) })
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
        if !ticket_usable(&ticket, now, client_ip) {
            return Box::pin(async { Ok(None) });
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

    /// Persist factors + optional login binding in the JSONB column (pre-1.0
    /// envelope; bare arrays remain readable as factors-only).
    fn factors_envelope(ticket: &MfaPendingTicket) -> Value {
        serde_json::json!({
            "factors": ticket.factors,
            "binding_kind": ticket.binding_kind,
            "tenant_id": ticket.tenant_id,
        })
    }

    fn ticket_from_row(
        token: String,
        user_id: String,
        client_ip: Option<String>,
        factors_raw: Value,
        expires_at_unix: u64,
    ) -> MfaPendingTicket {
        let (factors, binding_kind, tenant_id) = match factors_raw {
            Value::Array(_) => (
                serde_json::from_value(factors_raw).unwrap_or_default(),
                None,
                None,
            ),
            Value::Object(map) => {
                let factors = map
                    .get("factors")
                    .cloned()
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or_default();
                let binding_kind = map
                    .get("binding_kind")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                let tenant_id = map
                    .get("tenant_id")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                (factors, binding_kind, tenant_id)
            }
            _ => (Vec::new(), None, None),
        };
        MfaPendingTicket {
            token,
            user_id,
            client_ip,
            factors,
            expires_at_unix,
            binding_kind,
            tenant_id,
        }
    }

    impl MfaPendingStore for PgMfaPendingStore {
        fn save<'a>(&'a self, ticket: MfaPendingTicket) -> MfaPendingFuture<'a, ()> {
            Box::pin(async move {
                let factors = factors_envelope(&ticket);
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

        fn peek<'a>(
            &'a self,
            token: &'a str,
            now: u64,
            client_ip: Option<&'a str>,
        ) -> MfaPendingFuture<'a, Option<MfaPendingTicket>> {
            Box::pin(async move {
                let row: Option<(String, String, Option<String>, Value, i64)> = sqlx::query_as(
                    "SELECT token, user_id, client_ip, factors, expires_at_unix
                     FROM forge_mfa_pending
                     WHERE token = $1 AND expires_at_unix >= $2",
                )
                .bind(token)
                .bind(now as i64)
                .fetch_optional(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
                let Some((tok, user_id, stored_ip, factors, exp)) = row else {
                    return Ok(None);
                };
                let ticket = ticket_from_row(tok, user_id, stored_ip, factors, exp as u64);
                if !ticket_usable(&ticket, now, client_ip) {
                    return Ok(None);
                }
                Ok(Some(ticket))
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
                let ticket = ticket_from_row(tok, user_id, stored_ip, factors, exp as u64);
                if !ticket_usable(&ticket, now, client_ip) {
                    return Ok(None);
                }
                Ok(Some(ticket))
            })
        }
    }
}

#[cfg(feature = "postgres")]
pub use pg::PgMfaPendingStore;

#[cfg(test)]
mod tests {
    use super::*;
    use forge_auth::unix_now;

    #[tokio::test]
    async fn mfa_pending_peek_does_not_consume() {
        let store = MemoryMfaPendingStore::new();
        let now = unix_now();
        let token = "pending-1".to_string();
        store
            .save(MfaPendingTicket {
                token: token.clone(),
                user_id: "u1".into(),
                client_ip: None,
                factors: vec!["webauthn".into()],
                expires_at_unix: now + MFA_PENDING_TTL_SECS,
                binding_kind: None,
                tenant_id: None,
            })
            .await
            .unwrap();
        let once = store.peek(&token, now, None).await.unwrap();
        assert!(once.is_some());
        let twice = store.peek(&token, now, None).await.unwrap();
        assert!(twice.is_some());
        let consumed = store.consume(&token, now, None).await.unwrap();
        assert!(consumed.is_some());
        assert!(store.peek(&token, now, None).await.unwrap().is_none());
    }
}
