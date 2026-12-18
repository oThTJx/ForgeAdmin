//! User↔domain membership (ADR-031 / MT1, design §3.1 / §6).

use super::{CatalogFuture, CatalogResult, RoleScope};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MembershipStatus {
    #[default]
    Active,
    Disabled,
}

impl MembershipStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Disabled => "disabled",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "active" => Some(Self::Active),
            "disabled" => Some(Self::Disabled),
            _ => None,
        }
    }
}

/// Error code a handler surfaces when it tried to grant deployment-domain roles
/// or a deployment membership to a user that already lives in a tenant
/// (design §3.1 — one identity domain per user).
pub const PLATFORM_ROLE_REQUIRES_PLATFORM_USER: &str = "platform_role_requires_platform_user";

/// Error code when a tenant membership is written for a user that already holds
/// a deployment membership (the reverse of
/// [`PLATFORM_ROLE_REQUIRES_PLATFORM_USER`]).
pub const TENANT_MEMBERSHIP_REQUIRES_TENANT_USER: &str = "tenant_membership_requires_tenant_user";

/// Active tenant membership row in `tenant_id`.
///
/// Assignment convenience for tests, samples and seeds: `role_ids` must be
/// tenant role ids (validated by the caller); `permissions` start empty and are
/// materialized by `authz_sync`.
pub fn active_membership(
    user_id: &str,
    tenant_id: &str,
    role_ids: Vec<String>,
    dept_id: Option<String>,
) -> UserTenantMembership {
    active_membership_at(user_id, tenant_id, role_ids, dept_id, 0)
}

/// [`active_membership`] stamped with the instant the row is minted.
///
/// Production write paths pass the current time instead of patching
/// `created_at_unix_ms` onto the constructor result; fixtures keep the
/// deterministic `0` of [`active_membership`].
pub fn active_membership_at(
    user_id: &str,
    tenant_id: &str,
    role_ids: Vec<String>,
    dept_id: Option<String>,
    created_at_unix_ms: i64,
) -> UserTenantMembership {
    UserTenantMembership {
        user_id: user_id.to_string(),
        scope: RoleScope::Tenant,
        tenant_id: Some(tenant_id.to_string()),
        role_ids,
        dept_id,
        permissions: Vec::new(),
        status: MembershipStatus::Active,
        created_at_unix_ms,
    }
}

/// One membership row (`forge_user_tenants`), parameterized by identity domain.
///
/// - `RoleScope::Tenant`: `tenant_id` is `Some(real id)` — the user belongs to
///   that tenant and may hold its roles.
/// - `RoleScope::Deployment`: `tenant_id` is `None` — a platform-domain
///   membership holding deployment roles.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UserTenantMembership {
    pub user_id: String,
    /// Identity domain of the row (`Tenant` when omitted on deserialize).
    #[serde(default)]
    pub scope: RoleScope,
    /// Owning tenant: `Some` for the tenant domain, `None` for the platform one.
    #[serde(default)]
    pub tenant_id: Option<String>,
    #[serde(default)]
    pub role_ids: Vec<String>,
    #[serde(default)]
    pub dept_id: Option<String>,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub status: MembershipStatus,
    #[serde(default)]
    pub created_at_unix_ms: i64,
}

/// Write invariant of one membership row's domain columns (same shape as
/// [`super::validate_role_domain`]).
pub fn validate_membership_domain(row: &UserTenantMembership) -> CatalogResult<()> {
    match row.scope {
        RoleScope::Tenant => {
            if row
                .tenant_id
                .as_deref()
                .map(str::trim)
                .unwrap_or_default()
                .is_empty()
            {
                return Err("membership.tenant.required".into());
            }
        }
        RoleScope::Deployment => {
            if row
                .tenant_id
                .as_deref()
                .is_some_and(|tenant| !tenant.trim().is_empty())
            {
                return Err("membership.scope.tenant_forbidden".into());
            }
        }
    }
    Ok(())
}

/// Pure assignment rule: a deployment-domain role or membership may only be
/// granted to a user that holds **no** tenant membership.
///
/// Kept store-free so the future platform-role write paths share one rule with
/// the tenant ones (design §3.1).
pub fn ensure_platform_assignment_allowed(
    scope: RoleScope,
    existing: &[UserTenantMembership],
) -> CatalogResult<()> {
    if scope != RoleScope::Deployment {
        return Ok(());
    }
    if existing.iter().any(|row| row.scope == RoleScope::Tenant) {
        return Err(PLATFORM_ROLE_REQUIRES_PLATFORM_USER.into());
    }
    Ok(())
}

/// Pure assignment rule: a tenant membership may only be granted to a user that
/// holds **no** deployment membership (design §3.1 mutual exclusion).
pub fn ensure_tenant_assignment_allowed(
    scope: RoleScope,
    existing: &[UserTenantMembership],
) -> CatalogResult<()> {
    if scope != RoleScope::Tenant {
        return Ok(());
    }
    if existing
        .iter()
        .any(|row| row.scope == RoleScope::Deployment)
    {
        return Err(TENANT_MEMBERSHIP_REQUIRES_TENANT_USER.into());
    }
    Ok(())
}

/// Membership rows keyed by `(user_id, scope, tenant_or_empty)`: the in-memory
/// twin of the `(user_id, scope, tenant_id)` domain unique key.
pub type MembershipMap = HashMap<(String, RoleScope, String), UserTenantMembership>;

fn membership_key(row: &UserTenantMembership) -> (String, RoleScope, String) {
    (
        row.user_id.clone(),
        row.scope,
        row.tenant_id.clone().unwrap_or_default(),
    )
}

pub trait MembershipStore: Send + Sync {
    fn list_memberships_for_user(
        &self,
        user_id: String,
    ) -> CatalogFuture<'_, Vec<UserTenantMembership>>;

    /// Tenant-domain membership of `user_id` in `tenant_id`.
    fn get_membership(
        &self,
        user_id: String,
        tenant_id: String,
    ) -> CatalogFuture<'_, Option<UserTenantMembership>>;

    /// Deployment-domain membership of `user_id` (at most one per user).
    fn get_platform_membership(
        &self,
        user_id: String,
    ) -> CatalogFuture<'_, Option<UserTenantMembership>>;

    fn save_membership(&self, row: UserTenantMembership) -> CatalogFuture<'_, ()>;

    /// Remove the tenant-domain membership of `user_id` in `tenant_id`.
    fn delete_membership(&self, user_id: String, tenant_id: String) -> CatalogFuture<'_, ()>;

    /// Remove the deployment-domain membership of `user_id`.
    fn delete_platform_membership(&self, user_id: String) -> CatalogFuture<'_, ()>;

    /// Active memberships whose tenant is also active (caller filters tenants).
    fn list_active_memberships_for_user(
        &self,
        user_id: String,
    ) -> CatalogFuture<'_, Vec<UserTenantMembership>> {
        Box::pin(async move {
            let rows = self.list_memberships_for_user(user_id).await?;
            Ok(rows
                .into_iter()
                .filter(|m| m.status == MembershipStatus::Active)
                .collect())
        })
    }

    fn list_memberships_for_tenant(
        &self,
        tenant_id: String,
    ) -> CatalogFuture<'_, Vec<UserTenantMembership>>;

    /// Deployment-domain memberships (platform users).
    fn list_platform_memberships(&self) -> CatalogFuture<'_, Vec<UserTenantMembership>>;

    /// Deployment-wide membership scan (platform maintenance: authorization
    /// propagation, dashboards, audits). Not an operator listing path.
    fn list_all_memberships(&self) -> CatalogFuture<'_, Vec<UserTenantMembership>>;
}

/// Sort tenant ids (`Option`) so deployment rows (`None`) come first, then a
/// deterministic tenant order.
fn sort_by_tenant(rows: &mut [UserTenantMembership]) {
    rows.sort_by(|a, b| a.tenant_id.cmp(&b.tenant_id));
}

impl MembershipStore for super::MemoryCatalog {
    fn list_memberships_for_user(
        &self,
        user_id: String,
    ) -> CatalogFuture<'_, Vec<UserTenantMembership>> {
        Box::pin(async move {
            let guard = self.inner.lock().expect("poison");
            let mut out: Vec<_> = guard
                .memberships
                .values()
                .filter(|m| m.user_id == user_id)
                .cloned()
                .collect();
            sort_by_tenant(&mut out);
            Ok(out)
        })
    }

    fn get_membership(
        &self,
        user_id: String,
        tenant_id: String,
    ) -> CatalogFuture<'_, Option<UserTenantMembership>> {
        Box::pin(async move {
            let guard = self.inner.lock().expect("poison");
            Ok(guard
                .memberships
                .get(&(user_id, RoleScope::Tenant, tenant_id))
                .cloned())
        })
    }

    fn get_platform_membership(
        &self,
        user_id: String,
    ) -> CatalogFuture<'_, Option<UserTenantMembership>> {
        Box::pin(async move {
            let guard = self.inner.lock().expect("poison");
            Ok(guard
                .memberships
                .get(&(user_id, RoleScope::Deployment, String::new()))
                .cloned())
        })
    }

    fn save_membership(&self, row: UserTenantMembership) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            validate_membership_domain(&row)?;
            let key = membership_key(&row);
            let mut guard = self.inner.lock().expect("poison");
            guard.memberships.insert(key, row);
            Ok(())
        })
    }

    fn delete_membership(&self, user_id: String, tenant_id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            guard
                .memberships
                .remove(&(user_id, RoleScope::Tenant, tenant_id));
            Ok(())
        })
    }

    fn delete_platform_membership(&self, user_id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            guard
                .memberships
                .remove(&(user_id, RoleScope::Deployment, String::new()));
            Ok(())
        })
    }

    fn list_memberships_for_tenant(
        &self,
        tenant_id: String,
    ) -> CatalogFuture<'_, Vec<UserTenantMembership>> {
        Box::pin(async move {
            let guard = self.inner.lock().expect("poison");
            let mut out: Vec<_> = guard
                .memberships
                .values()
                .filter(|m| {
                    m.scope == RoleScope::Tenant
                        && m.tenant_id.as_deref() == Some(tenant_id.as_str())
                })
                .cloned()
                .collect();
            out.sort_by(|a, b| a.user_id.cmp(&b.user_id));
            Ok(out)
        })
    }

    fn list_platform_memberships(&self) -> CatalogFuture<'_, Vec<UserTenantMembership>> {
        Box::pin(async move {
            let guard = self.inner.lock().expect("poison");
            let mut out: Vec<_> = guard
                .memberships
                .values()
                .filter(|m| m.scope == RoleScope::Deployment)
                .cloned()
                .collect();
            out.sort_by(|a, b| a.user_id.cmp(&b.user_id));
            Ok(out)
        })
    }

    fn list_all_memberships(&self) -> CatalogFuture<'_, Vec<UserTenantMembership>> {
        Box::pin(async move {
            let guard = self.inner.lock().expect("poison");
            let mut out: Vec<_> = guard.memberships.values().cloned().collect();
            out.sort_by(|a, b| {
                a.user_id
                    .cmp(&b.user_id)
                    .then_with(|| a.scope.as_str().cmp(b.scope.as_str()))
                    .then_with(|| a.tenant_id.cmp(&b.tenant_id))
            });
            Ok(out)
        })
    }
}

/// Standalone memory store when a catalog is not needed.
#[derive(Clone, Default)]
pub struct MemoryMembershipStore {
    inner: Arc<Mutex<MembershipMap>>,
}

impl MemoryMembershipStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl MembershipStore for MemoryMembershipStore {
    fn list_memberships_for_user(
        &self,
        user_id: String,
    ) -> CatalogFuture<'_, Vec<UserTenantMembership>> {
        Box::pin(async move {
            let guard = self.inner.lock().expect("poison");
            let mut out: Vec<_> = guard
                .values()
                .filter(|m| m.user_id == user_id)
                .cloned()
                .collect();
            sort_by_tenant(&mut out);
            Ok(out)
        })
    }

    fn get_membership(
        &self,
        user_id: String,
        tenant_id: String,
    ) -> CatalogFuture<'_, Option<UserTenantMembership>> {
        Box::pin(async move {
            let guard = self.inner.lock().expect("poison");
            Ok(guard.get(&(user_id, RoleScope::Tenant, tenant_id)).cloned())
        })
    }

    fn get_platform_membership(
        &self,
        user_id: String,
    ) -> CatalogFuture<'_, Option<UserTenantMembership>> {
        Box::pin(async move {
            let guard = self.inner.lock().expect("poison");
            Ok(guard
                .get(&(user_id, RoleScope::Deployment, String::new()))
                .cloned())
        })
    }

    fn save_membership(&self, row: UserTenantMembership) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            validate_membership_domain(&row)?;
            let key = membership_key(&row);
            let mut guard = self.inner.lock().expect("poison");
            guard.insert(key, row);
            Ok(())
        })
    }

    fn delete_membership(&self, user_id: String, tenant_id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            guard.remove(&(user_id, RoleScope::Tenant, tenant_id));
            Ok(())
        })
    }

    fn delete_platform_membership(&self, user_id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            guard.remove(&(user_id, RoleScope::Deployment, String::new()));
            Ok(())
        })
    }

    fn list_memberships_for_tenant(
        &self,
        tenant_id: String,
    ) -> CatalogFuture<'_, Vec<UserTenantMembership>> {
        Box::pin(async move {
            let guard = self.inner.lock().expect("poison");
            let mut out: Vec<_> = guard
                .values()
                .filter(|m| {
                    m.scope == RoleScope::Tenant
                        && m.tenant_id.as_deref() == Some(tenant_id.as_str())
                })
                .cloned()
                .collect();
            out.sort_by(|a, b| a.user_id.cmp(&b.user_id));
            Ok(out)
        })
    }

    fn list_platform_memberships(&self) -> CatalogFuture<'_, Vec<UserTenantMembership>> {
        Box::pin(async move {
            let guard = self.inner.lock().expect("poison");
            let mut out: Vec<_> = guard
                .values()
                .filter(|m| m.scope == RoleScope::Deployment)
                .cloned()
                .collect();
            out.sort_by(|a, b| a.user_id.cmp(&b.user_id));
            Ok(out)
        })
    }

    fn list_all_memberships(&self) -> CatalogFuture<'_, Vec<UserTenantMembership>> {
        Box::pin(async move {
            let guard = self.inner.lock().expect("poison");
            let mut out: Vec<_> = guard.values().cloned().collect();
            out.sort_by(|a, b| {
                a.user_id
                    .cmp(&b.user_id)
                    .then_with(|| a.scope.as_str().cmp(b.scope.as_str()))
                    .then_with(|| a.tenant_id.cmp(&b.tenant_id))
            });
            Ok(out)
        })
    }
}
