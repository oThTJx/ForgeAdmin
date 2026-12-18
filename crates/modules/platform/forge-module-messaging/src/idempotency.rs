//! Durable claim → commit → release idempotency keys.

use forge_kernel::core::TenantId;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub type IdempotencyFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

/// Daily GC job name (purge rows older than 30 days).
pub const JOB_IDEMPOTENCY_GC: &str = "messaging.idempotency_gc";

pub const SCOPE_NOTIFY: &str = "notify";
pub const SCOPE_CAMPAIGN: &str = "campaign";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaimOutcome {
    New,
    Replay { subject_id: String },
    InProgress,
    Conflict,
}

pub trait IdempotencyStore: Send + Sync {
    /// Claim `key` inside `tenant` (ADR-031 §1). The tenant is a required
    /// argument, never inferred: two tenants using the same key are independent.
    fn claim<'a>(
        &'a self,
        tenant: &'a TenantId,
        scope: &'a str,
        key: &'a str,
        payload_hash: &'a str,
    ) -> IdempotencyFuture<'a, ClaimOutcome>;
    fn commit<'a>(
        &'a self,
        tenant: &'a TenantId,
        scope: &'a str,
        key: &'a str,
        subject_id: &'a str,
    ) -> IdempotencyFuture<'a, ()>;
    fn release<'a>(
        &'a self,
        tenant: &'a TenantId,
        scope: &'a str,
        key: &'a str,
    ) -> IdempotencyFuture<'a, ()>;
    /// Deployment-wide retention sweep: deletes rows older than `cutoff` for
    /// every tenant and returns only the affected row count (no tenant data is
    /// read). Every tenant-scoped read/write goes through the methods above.
    fn purge_before<'a>(&'a self, cutoff: u64) -> IdempotencyFuture<'a, u64>;
}

#[derive(Clone, Debug)]
struct IdemRow {
    subject_id: String,
    payload_hash: String,
    created_at: u64,
}

#[derive(Default)]
pub struct MemoryIdempotencyStore {
    /// Keyed by `(tenant_id, scope, key)` — the baseline primary key.
    inner: Mutex<HashMap<(String, String, String), IdemRow>>,
}

impl MemoryIdempotencyStore {
    pub fn new() -> Self {
        Self::default()
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn decide_conflict(existing: &IdemRow, payload_hash: &str) -> ClaimOutcome {
    if existing.subject_id.is_empty() {
        return ClaimOutcome::InProgress;
    }
    if existing.payload_hash == payload_hash {
        ClaimOutcome::Replay {
            subject_id: existing.subject_id.clone(),
        }
    } else {
        ClaimOutcome::Conflict
    }
}

impl IdempotencyStore for MemoryIdempotencyStore {
    fn claim<'a>(
        &'a self,
        tenant: &'a TenantId,
        scope: &'a str,
        key: &'a str,
        payload_hash: &'a str,
    ) -> IdempotencyFuture<'a, ClaimOutcome> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let map_key = idem_key(tenant, scope, key);
        if let Some(existing) = g.get(&map_key) {
            let outcome = decide_conflict(existing, payload_hash);
            return Box::pin(async move { Ok(outcome) });
        }
        g.insert(
            map_key,
            IdemRow {
                subject_id: String::new(),
                payload_hash: payload_hash.to_string(),
                created_at: unix_now(),
            },
        );
        Box::pin(async { Ok(ClaimOutcome::New) })
    }

    fn commit<'a>(
        &'a self,
        tenant: &'a TenantId,
        scope: &'a str,
        key: &'a str,
        subject_id: &'a str,
    ) -> IdempotencyFuture<'a, ()> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(row) = g.get_mut(&idem_key(tenant, scope, key)) {
            row.subject_id = subject_id.to_string();
        }
        Box::pin(async { Ok(()) })
    }

    fn release<'a>(
        &'a self,
        tenant: &'a TenantId,
        scope: &'a str,
        key: &'a str,
    ) -> IdempotencyFuture<'a, ()> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&idem_key(tenant, scope, key));
        Box::pin(async { Ok(()) })
    }

    fn purge_before<'a>(&'a self, cutoff: u64) -> IdempotencyFuture<'a, u64> {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let before = g.len();
        g.retain(|_, row| row.created_at >= cutoff);
        let removed = (before - g.len()) as u64;
        Box::pin(async move { Ok(removed) })
    }
}

fn idem_key(tenant: &TenantId, scope: &str, key: &str) -> (String, String, String) {
    (
        tenant.as_str().to_string(),
        scope.to_string(),
        key.to_string(),
    )
}

/// SHA-256 hex digest of a stable JSON payload.
pub fn payload_hash_json(value: &serde_json::Value) -> String {
    use sha2::{Digest, Sha256};
    let bytes = serde_json::to_vec(value).unwrap_or_default();
    let digest = Sha256::digest(&bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(feature = "postgres")]
mod pg {
    use super::*;
    use forge_data_postgres::PgDatabase;

    pub struct PgIdempotencyStore {
        db: PgDatabase,
    }

    impl PgIdempotencyStore {
        pub fn new(db: PgDatabase) -> Self {
            Self { db }
        }
    }

    fn map_sqlx(e: sqlx::Error) -> String {
        format!("db: {e}")
    }

    impl IdempotencyStore for PgIdempotencyStore {
        fn claim<'a>(
            &'a self,
            tenant: &'a TenantId,
            scope: &'a str,
            key: &'a str,
            payload_hash: &'a str,
        ) -> IdempotencyFuture<'a, ClaimOutcome> {
            Box::pin(async move {
                let inserted = sqlx::query(
                    "INSERT INTO messaging_idempotency
                       (tenant_id, scope, key, subject_id, payload_hash, created_at)
                     VALUES ($1, $2, $3, '', $4, $5)
                     ON CONFLICT DO NOTHING",
                )
                .bind(tenant.as_str())
                .bind(scope)
                .bind(key)
                .bind(payload_hash)
                .bind(unix_now() as i64)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?
                .rows_affected();
                if inserted > 0 {
                    return Ok(ClaimOutcome::New);
                }
                let row: Option<(String, String)> = sqlx::query_as(
                    "SELECT subject_id, payload_hash FROM messaging_idempotency
                     WHERE tenant_id = $1 AND scope = $2 AND key = $3",
                )
                .bind(tenant.as_str())
                .bind(scope)
                .bind(key)
                .fetch_optional(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                let Some((subject_id, existing_hash)) = row else {
                    return Ok(ClaimOutcome::New);
                };
                Ok(decide_conflict(
                    &IdemRow {
                        subject_id,
                        payload_hash: existing_hash,
                        created_at: 0,
                    },
                    payload_hash,
                ))
            })
        }

        fn commit<'a>(
            &'a self,
            tenant: &'a TenantId,
            scope: &'a str,
            key: &'a str,
            subject_id: &'a str,
        ) -> IdempotencyFuture<'a, ()> {
            Box::pin(async move {
                sqlx::query(
                    "UPDATE messaging_idempotency SET subject_id = $4
                     WHERE tenant_id = $1 AND scope = $2 AND key = $3",
                )
                .bind(tenant.as_str())
                .bind(scope)
                .bind(key)
                .bind(subject_id)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(())
            })
        }

        fn release<'a>(
            &'a self,
            tenant: &'a TenantId,
            scope: &'a str,
            key: &'a str,
        ) -> IdempotencyFuture<'a, ()> {
            Box::pin(async move {
                sqlx::query(
                    "DELETE FROM messaging_idempotency
                     WHERE tenant_id = $1 AND scope = $2 AND key = $3",
                )
                .bind(tenant.as_str())
                .bind(scope)
                .bind(key)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(())
            })
        }

        fn purge_before<'a>(&'a self, cutoff: u64) -> IdempotencyFuture<'a, u64> {
            Box::pin(async move {
                let result = sqlx::query("DELETE FROM messaging_idempotency WHERE created_at < $1")
                    .bind(cutoff as i64)
                    .execute(self.db.pool())
                    .await
                    .map_err(map_sqlx)?;
                Ok(result.rows_affected())
            })
        }
    }
}

#[cfg(feature = "postgres")]
pub use pg::PgIdempotencyStore;
