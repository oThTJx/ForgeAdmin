//! User↔tenant membership (ADR-031 / MT1).

use super::CatalogFuture;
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

/// Active membership row in `tenant_id`.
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
    UserTenantMembership {
        user_id: user_id.to_string(),
        tenant_id: tenant_id.to_string(),
        role_ids,
        dept_id,
        permissions: Vec::new(),
        status: MembershipStatus::Active,
        created_at_unix_ms: 0,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserTenantMembership {
    pub user_id: String,
    pub tenant_id: String,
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

pub trait MembershipStore: Send + Sync {
    fn list_memberships_for_user(
        &self,
        user_id: String,
    ) -> CatalogFuture<'_, Vec<UserTenantMembership>>;

    fn get_membership(
        &self,
        user_id: String,
        tenant_id: String,
    ) -> CatalogFuture<'_, Option<UserTenantMembership>>;

    fn save_membership(&self, row: UserTenantMembership) -> CatalogFuture<'_, ()>;

    fn delete_membership(&self, user_id: String, tenant_id: String) -> CatalogFuture<'_, ()>;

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

    /// Deployment-wide membership scan (platform maintenance: authorization
    /// propagation, dashboards, audits). Not an operator listing path.
    fn list_all_memberships(&self) -> CatalogFuture<'_, Vec<UserTenantMembership>>;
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
            out.sort_by(|a, b| a.tenant_id.cmp(&b.tenant_id));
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
            Ok(guard.memberships.get(&(user_id, tenant_id)).cloned())
        })
    }

    fn save_membership(&self, row: UserTenantMembership) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            guard
                .memberships
                .insert((row.user_id.clone(), row.tenant_id.clone()), row);
            Ok(())
        })
    }

    fn delete_membership(&self, user_id: String, tenant_id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            guard.memberships.remove(&(user_id, tenant_id));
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
                .filter(|m| m.tenant_id == tenant_id)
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
                    .then_with(|| a.tenant_id.cmp(&b.tenant_id))
            });
            Ok(out)
        })
    }
}

/// Test helper: empty shared membership map (also used by `MemoryCatalog::Inner`).
pub type MembershipMap = HashMap<(String, String), UserTenantMembership>;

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
            out.sort_by(|a, b| a.tenant_id.cmp(&b.tenant_id));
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
            Ok(guard.get(&(user_id, tenant_id)).cloned())
        })
    }

    fn save_membership(&self, row: UserTenantMembership) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            guard.insert((row.user_id.clone(), row.tenant_id.clone()), row);
            Ok(())
        })
    }

    fn delete_membership(&self, user_id: String, tenant_id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            guard.remove(&(user_id, tenant_id));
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
                .filter(|m| m.tenant_id == tenant_id)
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
                    .then_with(|| a.tenant_id.cmp(&b.tenant_id))
            });
            Ok(out)
        })
    }
}
