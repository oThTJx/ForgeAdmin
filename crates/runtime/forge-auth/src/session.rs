use crate::error::{AuthError, AuthResult};
use forge_kernel::core::SINGLE_TENANT_ID;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

/// Session-bound tenant authority (ADR-031). Never encoded as empty `tenant_id`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TenantBinding {
    /// Bound to a concrete tenant id (non-empty).
    Tenant { tenant_id: String },
    /// Platform-domain context (no membership): no business tenant. Used in
    /// both `single` and `multi`; single-mode data access still stamps `default`.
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

/// Triple-shell session scope (control / tenant_base / product).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionScope {
    Control,
    TenantBase,
    Product,
}

impl SessionScope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Control => "control",
            Self::TenantBase => "tenant_base",
            Self::Product => "product",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "control" => Some(Self::Control),
            "tenant_base" => Some(Self::TenantBase),
            "product" => Some(Self::Product),
            _ => None,
        }
    }
}

/// Identity domain stamped on the session (deployment vs tenant membership).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IdentityDomain {
    Deployment,
    Tenant,
}

impl IdentityDomain {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Deployment => "deployment",
            Self::Tenant => "tenant",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "deployment" => Some(Self::Deployment),
            "tenant" => Some(Self::Tenant),
            _ => None,
        }
    }

    pub fn from_binding(tenant: &TenantBinding) -> Self {
        match tenant {
            TenantBinding::Global => Self::Deployment,
            TenantBinding::Tenant { .. } => Self::Tenant,
        }
    }
}

/// Infer the only legal `(scope, identity_domain)` for a binding + product.
///
/// | scope        | identity_domain | tenant_binding | product_id |
/// | control      | deployment      | Global         | None       |
/// | tenant_base  | tenant          | Tenant(id)     | None       |
/// | product      | tenant          | Tenant(id)     | Some(P)    |
pub fn infer_session_shell(
    tenant: &TenantBinding,
    product_id: Option<&str>,
) -> Result<(SessionScope, IdentityDomain), String> {
    let product = product_id.map(str::trim).filter(|s| !s.is_empty());
    match (tenant, product) {
        (TenantBinding::Global, None) => Ok((SessionScope::Control, IdentityDomain::Deployment)),
        (TenantBinding::Tenant { .. }, None) => {
            Ok((SessionScope::TenantBase, IdentityDomain::Tenant))
        }
        (TenantBinding::Tenant { .. }, Some(_)) => {
            Ok((SessionScope::Product, IdentityDomain::Tenant))
        }
        (TenantBinding::Global, Some(_)) => {
            Err("control session cannot carry product_id".into())
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SessionRecord {
    pub session_id: String,
    pub user_id: String,
    pub perm_version: u64,
    /// Entry (port) bound at login (ADR-010).
    pub entry_id: Option<String>,
    pub created_at_unix: u64,
    /// When `Some` and now >= value, session is dead.
    pub expires_at_unix: Option<u64>,
    /// Effective tenant for this session (ADR-031).
    pub tenant: TenantBinding,
    /// Triple-shell scope; must match [`infer_session_shell`].
    pub scope: SessionScope,
    /// Deployment vs tenant membership domain; must match the binding.
    pub identity_domain: IdentityDomain,
    /// Bound product catalog id (session scope); menus/routes derive from its
    /// app set. The only business scope a session carries — there is no
    /// application binding.
    pub product_id: Option<String>,
    /// Stable tenant-product instance (`tenant_product_id`) bound to a product
    /// shell; required for product scope and forbidden for control/tenant_base.
    #[serde(default)]
    pub tenant_product_id: Option<String>,
    /// Permission snapshot captured when the session was minted.
    ///
    /// Only API-key sessions use it as an upper bound: their snapshot is the
    /// key's scope after capping by the actor's grants, so anything resolved
    /// later must never widen it.
    #[serde(default)]
    pub permissions: Vec<String>,
    /// True when this session satisfied MFA (or completed it at login).
    /// Enforced only when the deployment requires platform-admin MFA.
    #[serde(default)]
    pub mfa_verified: bool,
    /// Support impersonation carried by this session (audited, time-boxed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub impersonation: Option<crate::impersonation::ImpersonationGrant>,
}

fn default_tenant_product_id(tenant: &TenantBinding, product_id: Option<&str>) -> Option<String> {
    let tenant_id = tenant.as_tenant_id()?;
    let product_id = product_id?;
    Some(format!("{tenant_id}:{product_id}"))
}

impl SessionRecord {
    /// Build a session and stamp `scope` / `identity_domain` from the legal table.
    pub fn build(
        session_id: impl AsRef<str>,
        user_id: impl AsRef<str>,
        permissions: Vec<String>,
        perm_version: u64,
        entry_id: Option<String>,
        created_at_unix: u64,
        expires_at_unix: Option<u64>,
        tenant: TenantBinding,
        product_id: Option<String>,
    ) -> Result<Self, String> {
        let product_id = product_id.and_then(|id| {
            let trimmed = id.trim().to_string();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            }
        });
        let (scope, identity_domain) = infer_session_shell(&tenant, product_id.as_deref())?;
        let tenant_product_id = default_tenant_product_id(&tenant, product_id.as_deref());
        let record = Self {
            session_id: session_id.as_ref().to_string(),
            user_id: user_id.as_ref().to_string(),
            perm_version,
            entry_id,
            created_at_unix,
            expires_at_unix,
            tenant,
            scope,
            identity_domain,
            product_id,
            tenant_product_id,
            permissions,
            mfa_verified: false,
            impersonation: None,
        };
        record.validate()?;
        Ok(record)
    }

    /// Mark whether this session satisfied MFA.
    pub fn with_mfa_verified(mut self, verified: bool) -> Self {
        self.mfa_verified = verified;
        self
    }

    /// Attach an impersonation grant and re-validate the session.
    pub fn with_impersonation(
        mut self,
        grant: crate::impersonation::ImpersonationGrant,
    ) -> Result<Self, String> {
        self.impersonation = Some(grant);
        self.validate()?;
        Ok(self)
    }

    /// Stamp shell fields from `tenant` + `product_id` and validate.
    pub fn with_inferred_shell(mut self) -> Result<Self, String> {
        let product_id = self.product_id.take().and_then(|id| {
            let trimmed = id.trim().to_string();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            }
        });
        let tenant_product_id = self.tenant_product_id.take().and_then(|id| {
            let trimmed = id.trim().to_string();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            }
        });
        let (scope, identity_domain) = infer_session_shell(&self.tenant, product_id.as_deref())?;
        let tenant_product_id = tenant_product_id
            .or_else(|| default_tenant_product_id(&self.tenant, product_id.as_deref()));
        self.scope = scope;
        self.identity_domain = identity_domain;
        self.product_id = product_id;
        self.tenant_product_id = tenant_product_id;
        self.validate()?;
        Ok(self)
    }

    /// Attach the stable tenant-product instance to a product-shell session.
    pub fn with_tenant_product_id(mut self, id: impl Into<String>) -> Result<Self, String> {
        let trimmed = id.into().trim().to_string();
        self.tenant_product_id = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        };
        self.validate()?;
        Ok(self)
    }

    pub fn validate(&self) -> Result<(), String> {
        let product = self
            .product_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let tenant_product = self
            .tenant_product_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if self.scope == SessionScope::Product {
            let Some(tenant_product) = tenant_product else {
                return Err("product session requires tenant_product_id".into());
            };
            if let (TenantBinding::Tenant { tenant_id }, Some(product_id)) = (&self.tenant, product) {
                if tenant_product != format!("{tenant_id}:{product_id}") {
                    return Err("tenant_product_id must match tenant:product instance".into());
                }
            }
        } else if tenant_product.is_some() {
            return Err("only product sessions may carry tenant_product_id".into());
        }
        if let Some(grant) = &self.impersonation {
            if self.scope == SessionScope::Control {
                return Err("impersonation sessions cannot use the control scope".into());
            }
            let Some(tenant) = self.tenant.as_tenant_id() else {
                return Err("impersonation requires a tenant binding".into());
            };
            if grant.tenant_id != tenant {
                return Err("impersonation tenant must match the session tenant".into());
            }
            if grant.actor_user_id.trim().is_empty() {
                return Err("impersonation actor is required".into());
            }
        }
        let (expected_scope, expected_domain) = infer_session_shell(&self.tenant, product)?;
        if self.scope != expected_scope {
            return Err(format!(
                "session scope `{}` incompatible with binding/product (expected `{}`)",
                self.scope.as_str(),
                expected_scope.as_str()
            ));
        }
        if self.identity_domain != expected_domain {
            return Err(format!(
                "session identity_domain `{}` incompatible with binding (expected `{}`)",
                self.identity_domain.as_str(),
                expected_domain.as_str()
            ));
        }
        if self.identity_domain != IdentityDomain::from_binding(&self.tenant) {
            return Err("identity_domain must match tenant binding".into());
        }
        match (&self.scope, &self.tenant, product) {
            (SessionScope::Control, TenantBinding::Global, None) => Ok(()),
            (SessionScope::TenantBase, TenantBinding::Tenant { .. }, None) => Ok(()),
            (SessionScope::Product, TenantBinding::Tenant { .. }, Some(_)) => Ok(()),
            _ => Err("illegal session shell combination".into()),
        }
    }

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
            session
                .validate()
                .map_err(|e| AuthError::Message(format!("invalid session: {e}")))?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legal_shell_combinations_round_trip() {
        let control = SessionRecord::build(
            "s1",
            "ops",
            vec![],
            1,
            None,
            1,
            None,
            TenantBinding::Global,
            None,
        )
        .unwrap();
        assert_eq!(control.scope, SessionScope::Control);
        assert_eq!(control.identity_domain, IdentityDomain::Deployment);

        let base = SessionRecord::build(
            "s2",
            "a1",
            vec![],
            1,
            None,
            1,
            None,
            TenantBinding::tenant("a"),
            None,
        )
        .unwrap();
        assert_eq!(base.scope, SessionScope::TenantBase);
        assert_eq!(base.identity_domain, IdentityDomain::Tenant);

        let product = SessionRecord::build(
            "s3",
            "a1",
            vec![],
            1,
            None,
            1,
            None,
            TenantBinding::tenant("a"),
            Some("commerce.suite".into()),
        )
        .unwrap()
        .with_tenant_product_id("a:commerce.suite")
        .unwrap();
        assert_eq!(product.scope, SessionScope::Product);
        assert_eq!(product.product_id.as_deref(), Some("commerce.suite"));
    }

    #[test]
    fn illegal_shell_combinations_are_rejected() {
        assert!(SessionRecord::build(
            "s",
            "u",
            vec![],
            1,
            None,
            1,
            None,
            TenantBinding::Global,
            Some("commerce.suite".into()),
        )
        .is_err());

        let mut bad = SessionRecord::build(
            "s",
            "u",
            vec![],
            1,
            None,
            1,
            None,
            TenantBinding::tenant("a"),
            None,
        )
        .unwrap();
        bad.scope = SessionScope::Control;
        assert!(bad.validate().is_err());

        bad = SessionRecord::build(
            "s",
            "u",
            vec![],
            1,
            None,
            1,
            None,
            TenantBinding::Global,
            None,
        )
        .unwrap();
        bad.identity_domain = IdentityDomain::Tenant;
        assert!(bad.validate().is_err());

        bad = SessionRecord::build(
            "s",
            "u",
            vec![],
            1,
            None,
            1,
            None,
            TenantBinding::tenant("a"),
            Some("commerce.suite".into()),
        )
        .unwrap()
        .with_tenant_product_id("a:commerce.suite")
        .unwrap();
        bad.scope = SessionScope::TenantBase;
        assert!(bad.validate().is_err());

        let mut bad = SessionRecord::build(
            "s",
            "u",
            vec![],
            1,
            None,
            1,
            None,
            TenantBinding::tenant("a"),
            Some("commerce.suite".into()),
        )
        .unwrap();
        bad.tenant_product_id = Some("b:commerce.suite".into());
        assert!(bad.validate().is_err());
    }

    #[tokio::test]
    async fn memory_store_rejects_illegal_session() {
        let store = MemorySessionStore::new();
        let mut session = SessionRecord::build(
            "s",
            "u",
            vec![],
            1,
            None,
            1,
            None,
            TenantBinding::Global,
            None,
        )
        .unwrap();
        session.product_id = Some("commerce.suite".into());
        let err = store.create(session).await.unwrap_err();
        assert!(matches!(err, AuthError::Message(_)));
    }

    #[test]
    fn session_json_round_trip_preserves_shell() {
        for (tenant, product) in [
            (TenantBinding::Global, None),
            (TenantBinding::tenant("a"), None),
            (TenantBinding::tenant("a"), Some("commerce.suite".into())),
        ] {
            let original = SessionRecord::build(
                "s-json",
                "u1",
                vec!["users.read".into()],
                3,
                Some("admin".into()),
                10,
                Some(99),
                tenant,
                product,
            )
            .unwrap();
            let original = if original.scope == SessionScope::Product {
                original.with_tenant_product_id("a:commerce.suite").unwrap()
            } else {
                original
            };
            let encoded = serde_json::to_string(&original).unwrap();
            let decoded: SessionRecord = serde_json::from_str(&encoded).unwrap();
            assert_eq!(decoded.session_id, original.session_id);
            assert_eq!(decoded.user_id, original.user_id);
            assert_eq!(decoded.perm_version, original.perm_version);
            assert_eq!(decoded.entry_id, original.entry_id);
            assert_eq!(decoded.created_at_unix, original.created_at_unix);
            assert_eq!(decoded.expires_at_unix, original.expires_at_unix);
            assert_eq!(decoded.tenant, original.tenant);
            assert_eq!(decoded.scope, original.scope);
            assert_eq!(decoded.identity_domain, original.identity_domain);
            assert_eq!(decoded.product_id, original.product_id);
            assert_eq!(decoded.tenant_product_id, original.tenant_product_id);
            decoded.validate().unwrap();
        }
    }
}
