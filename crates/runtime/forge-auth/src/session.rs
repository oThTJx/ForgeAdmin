use crate::error::AuthResult;
use forge_kernel::core::SINGLE_TENANT_ID;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

/// Session-bound tenant authority (ADR-031). Never encoded as empty `tenant_id`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "redis", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "redis", serde(tag = "kind", rename_all = "snake_case"))]
pub enum TenantBinding {
    /// Bound to a concrete tenant id (non-empty).
    Tenant { tenant_id: String },
    /// Platform-admin Global context (`multi` only); no business tenant.
    Global,
}

impl TenantBinding {
    pub fn tenant(tenant_id: impl Into<String>) -> Self {
        Self::Tenant {
            tenant_id: tenant_id.into(),
        }
    }

    /// Reserved `default` tenant used by `FORGE_TENANT_MODE=single`.
    pub fn single_default() -> Self {
        Self::tenant(SINGLE_TENANT_ID)
    }

    pub fn as_tenant_id(&self) -> Option<&str> {
        match self {
            Self::Tenant { tenant_id } => Some(tenant_id.as_str()),
            Self::Global => None,
        }
    }

    pub fn binding_kind(&self) -> &'static str {
        match self {
            Self::Tenant { .. } => "tenant",
            Self::Global => "global",
        }
    }

    pub fn from_parts(kind: &str, tenant_id: Option<&str>) -> Result<Self, String> {
        match kind {
            "global" => {
                if tenant_id.is_some() {
                    return Err("global binding must not carry tenant_id".into());
                }
                Ok(Self::Global)
            }
            "tenant" => {
                let id = tenant_id
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| "tenant binding requires tenant_id".to_string())?;
                Ok(Self::tenant(id))
            }
            other => Err(format!("unknown session binding_kind `{other}`")),
        }
    }
}

#[derive(Debug, Clone)]
#[cfg_attr(feature = "redis", derive(serde::Serialize, serde::Deserialize))]
pub struct SessionRecord {
    pub session_id: String,
    pub user_id: String,
    /// Snapshot at login — must not be trusted alone (ADR-002).
    pub permissions: Vec<String>,
    pub perm_version: u64,
    /// Entry (port) bound at login (ADR-010).
    pub entry_id: Option<String>,
    pub created_at_unix: u64,
    /// When `Some` and now >= value, session is dead.
    pub expires_at_unix: Option<u64>,
    /// Effective tenant for this session (ADR-031).
    pub tenant: TenantBinding,
    /// Bound application key (`forge.app.*`); cleared on Global / tenant switch.
    pub app_key: Option<String>,
    /// Bound product (session scope); menus/routes derive from its app set.
    pub product_id: Option<String>,
}

impl SessionRecord {
    pub fn is_expired(&self, now_unix: u64) -> bool {
        self.expires_at_unix
            .map(|exp| now_unix >= exp)
            .unwrap_or(false)
    }

    pub fn is_expired_now(&self) -> bool {
        self.is_expired(unix_now())
    }
}

pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn expiry_from_ttl(ttl: Option<Duration>, now: u64) -> Option<u64> {
    ttl.map(|d| now.saturating_add(d.as_secs()))
}

pub type SessionStoreFuture<'a, T> = Pin<Box<dyn Future<Output = AuthResult<T>> + Send + 'a>>;

pub trait SessionStore: Send + Sync {
    fn create(&self, session: SessionRecord) -> SessionStoreFuture<'_, ()>;
    fn get(&self, session_id: &str) -> SessionStoreFuture<'_, Option<SessionRecord>>;
    fn delete(&self, session_id: &str) -> SessionStoreFuture<'_, ()>;
    fn revoke_user(&self, user_id: &str) -> SessionStoreFuture<'_, usize>;
    /// Revoke every session for `user_id` except an optional keep-alive id
    /// (self-service password change / reset flows).
    fn revoke_user_except(
        &self,
        user_id: &str,
        keep_session_id: Option<&str>,
    ) -> SessionStoreFuture<'_, usize> {
        match keep_session_id {
            None => self.revoke_user(user_id),
            Some(keep) => {
                let user_id = user_id.to_string();
                let keep = keep.to_string();
                Box::pin(async move {
                    let sessions = self.list_sessions().await?;
                    let mut n = 0usize;
                    for s in sessions {
                        if s.user_id == user_id && s.session_id != keep {
                            self.delete(&s.session_id).await?;
                            n += 1;
                        }
                    }
                    Ok(n)
                })
            }
        }
    }
    /// Active sessions for admin online-user views. Ids are opaque kick handles.
    fn list_sessions(&self) -> SessionStoreFuture<'_, Vec<SessionRecord>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

pub fn new_session_id() -> String {
    Uuid::new_v4().to_string()
}

/// SHA-256 hex digest of a bearer token for at-rest storage / opaque kick handles.
/// Used by Postgres and Redis session backends so list/kick never expose live bearers.
pub fn hash_session_token(token: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(token.as_bytes());
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

#[derive(Clone, Default)]
pub struct MemorySessionStore {
    by_id: Arc<Mutex<HashMap<String, SessionRecord>>>,
}

impl MemorySessionStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl SessionStore for MemorySessionStore {
    fn create(&self, session: SessionRecord) -> SessionStoreFuture<'_, ()> {
        Box::pin(async move {
            let mut guard = self.by_id.lock().expect("poison");
            guard.insert(session.session_id.clone(), session);
            Ok(())
        })
    }

    fn get(&self, session_id: &str) -> SessionStoreFuture<'_, Option<SessionRecord>> {
        let session_id = session_id.to_string();
        Box::pin(async move {
            let mut guard = self.by_id.lock().expect("poison");
            let now = unix_now();
            match guard.get(&session_id) {
                Some(s) if s.is_expired(now) => {
                    guard.remove(&session_id);
                    Ok(None)
                }
                Some(s) => Ok(Some(s.clone())),
                None => Ok(None),
            }
        })
    }

    fn delete(&self, session_id: &str) -> SessionStoreFuture<'_, ()> {
        let session_id = session_id.to_string();
        Box::pin(async move {
            let mut guard = self.by_id.lock().expect("poison");
            guard.remove(&session_id);
            Ok(())
        })
    }

    fn revoke_user(&self, user_id: &str) -> SessionStoreFuture<'_, usize> {
        let user_id = user_id.to_string();
        Box::pin(async move {
            let mut guard = self.by_id.lock().expect("poison");
            let before = guard.len();
            guard.retain(|_, s| s.user_id != user_id);
            Ok(before - guard.len())
        })
    }

    fn revoke_user_except(
        &self,
        user_id: &str,
        keep_session_id: Option<&str>,
    ) -> SessionStoreFuture<'_, usize> {
        let user_id = user_id.to_string();
        let keep = keep_session_id.map(str::to_string);
        Box::pin(async move {
            let mut guard = self.by_id.lock().expect("poison");
            let before = guard.len();
            guard.retain(|_, s| {
                if s.user_id != user_id {
                    return true;
                }
                match &keep {
                    Some(k) => s.session_id == *k,
                    None => false,
                }
            });
            Ok(before - guard.len())
        })
    }

    fn list_sessions(&self) -> SessionStoreFuture<'_, Vec<SessionRecord>> {
        Box::pin(async move {
            let mut guard = self.by_id.lock().expect("poison");
            let now = unix_now();
            guard.retain(|_, s| !s.is_expired(now));
            let mut out: Vec<_> = guard.values().cloned().collect();
            out.sort_by_key(|s| std::cmp::Reverse(s.created_at_unix));
            Ok(out)
        })
    }
}
