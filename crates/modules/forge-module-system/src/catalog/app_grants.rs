//! Application grants (`forge_user_apps`, ADR-030 §4.2).
//!
//! One row model for both scopes: `deployment` rows carry no tenant
//! (`tenant_id IS NULL`), `tenant` rows always name a real tenant. There is no
//! empty-string global sentinel. Resolution for a session is
//! `deployment rows ∪ tenant rows for the effective tenant`
//! ([`effective_app_keys`]).

use super::{CatalogFuture, CatalogResult};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Where a grant applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppGrantScope {
    /// Deployment-wide grant; `tenant_id` must be `None`.
    Deployment,
    /// Tenant-bound grant; `tenant_id` must be a real (non-empty) id.
    Tenant,
}

impl AppGrantScope {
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
}

/// One `forge_user_apps` row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppGrantRecord {
    pub user_id: String,
    pub app_key: String,
    pub scope: AppGrantScope,
    pub tenant_id: Option<String>,
    #[serde(default)]
    pub created_at_unix_ms: u64,
}

/// Shape rule shared by the memory store, the PG store and the HTTP layer.
///
/// `deployment` ⇔ `tenant_id IS NULL`; `tenant` requires a non-empty id. An
/// empty string is never a global marker.
pub fn validate_grant_shape(scope: AppGrantScope, tenant_id: Option<&str>) -> Result<(), String> {
    match (scope, tenant_id) {
        (AppGrantScope::Deployment, None) => Ok(()),
        (AppGrantScope::Deployment, Some(_)) => {
            Err("app grant: deployment scope carries no tenant".into())
        }
        (AppGrantScope::Tenant, None) => Err("app grant: tenant scope requires a tenant".into()),
        (AppGrantScope::Tenant, Some(tenant)) if tenant.trim().is_empty() => {
            Err("app grant: tenant id must not be empty".into())
        }
        (AppGrantScope::Tenant, Some(_)) => Ok(()),
    }
}

impl AppGrantRecord {
    pub fn new(
        user_id: impl Into<String>,
        app_key: impl Into<String>,
        scope: AppGrantScope,
        tenant_id: Option<String>,
        created_at_unix_ms: u64,
    ) -> Result<Self, String> {
        validate_grant_shape(scope, tenant_id.as_deref())?;
        Ok(Self {
            user_id: user_id.into(),
            app_key: app_key.into(),
            scope,
            tenant_id,
            created_at_unix_ms,
        })
    }
}

/// Persistence contract for application grants (ADR-030 §4).
pub trait AppGrantStore: Send + Sync {
    /// Every grant row of one user (both scopes).
    fn list_app_grants(&self, user_id: String) -> CatalogFuture<'_, Vec<AppGrantRecord>>;

    /// Idempotent assign (unique on `(scope, tenant_id, user_id, app_key)`).
    fn save_app_grant(&self, grant: AppGrantRecord) -> CatalogFuture<'_, ()>;

    fn delete_app_grant(
        &self,
        user_id: String,
        scope: AppGrantScope,
        tenant_id: Option<String>,
        app_key: String,
    ) -> CatalogFuture<'_, ()>;

    /// Cascade hook: grants never outlive a tenant.
    fn delete_app_grants_for_tenant(&self, tenant_id: String) -> CatalogFuture<'_, u64>;

    /// Tenant-scoped rows only (platform operators auditing a tenant).
    fn list_app_grants_for_tenant(
        &self,
        tenant_id: String,
    ) -> CatalogFuture<'_, Vec<AppGrantRecord>>;
}

/// Granted application keys for `user_id` in `tenant_id`:
/// deployment rows ∪ tenant rows of that tenant.
///
/// `tenant_id == None` resolves deployment rows only (Global session / no
/// tenant context) — never a wildcard over every tenant.
pub async fn effective_app_keys(
    store: &dyn AppGrantStore,
    user_id: &str,
    tenant_id: Option<&str>,
) -> CatalogResult<BTreeSet<String>> {
    let rows = store.list_app_grants(user_id.to_string()).await?;
    Ok(rows
        .into_iter()
        .filter(|row| match (row.scope, tenant_id) {
            (AppGrantScope::Deployment, _) => true,
            (AppGrantScope::Tenant, Some(tenant)) => row.tenant_id.as_deref() == Some(tenant),
            (AppGrantScope::Tenant, None) => false,
        })
        .map(|row| row.app_key)
        .collect())
}

/// Current time in milliseconds (matches `created_at_unix_ms` columns).
pub fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

impl AppGrantStore for super::MemoryCatalog {
    fn list_app_grants(&self, user_id: String) -> CatalogFuture<'_, Vec<AppGrantRecord>> {
        Box::pin(async move {
            let guard = self.inner.lock().expect("poison");
            let mut out: Vec<_> = guard
                .app_grants
                .iter()
                .filter(|row| row.user_id == user_id)
                .cloned()
                .collect();
            out.sort_by(|a, b| {
                a.app_key
                    .cmp(&b.app_key)
                    .then_with(|| a.scope.as_str().cmp(b.scope.as_str()))
                    .then_with(|| a.tenant_id.cmp(&b.tenant_id))
            });
            Ok(out)
        })
    }

    fn save_app_grant(&self, grant: AppGrantRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            validate_grant_shape(grant.scope, grant.tenant_id.as_deref())?;
            let mut guard = self.inner.lock().expect("poison");
            let exists = guard.app_grants.iter().any(|row| {
                row.user_id == grant.user_id
                    && row.app_key == grant.app_key
                    && row.scope == grant.scope
                    && row.tenant_id == grant.tenant_id
            });
            if !exists {
                guard.app_grants.push(grant);
            }
            Ok(())
        })
    }

    fn delete_app_grant(
        &self,
        user_id: String,
        scope: AppGrantScope,
        tenant_id: Option<String>,
        app_key: String,
    ) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            guard.app_grants.retain(|row| {
                !(row.user_id == user_id
                    && row.app_key == app_key
                    && row.scope == scope
                    && row.tenant_id == tenant_id)
            });
            Ok(())
        })
    }

    fn delete_app_grants_for_tenant(&self, tenant_id: String) -> CatalogFuture<'_, u64> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            let before = guard.app_grants.len();
            guard.app_grants.retain(|row| {
                !(row.scope == AppGrantScope::Tenant
                    && row.tenant_id.as_deref() == Some(tenant_id.as_str()))
            });
            Ok((before - guard.app_grants.len()) as u64)
        })
    }

    fn list_app_grants_for_tenant(
        &self,
        tenant_id: String,
    ) -> CatalogFuture<'_, Vec<AppGrantRecord>> {
        Box::pin(async move {
            let guard = self.inner.lock().expect("poison");
            let mut out: Vec<_> = guard
                .app_grants
                .iter()
                .filter(|row| {
                    row.scope == AppGrantScope::Tenant
                        && row.tenant_id.as_deref() == Some(tenant_id.as_str())
                })
                .cloned()
                .collect();
            out.sort_by(|a, b| {
                a.app_key
                    .cmp(&b.app_key)
                    .then_with(|| a.user_id.cmp(&b.user_id))
            });
            Ok(out)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shape_rules_reject_empty_string_sentinel() {
        assert!(validate_grant_shape(AppGrantScope::Deployment, None).is_ok());
        assert!(validate_grant_shape(AppGrantScope::Deployment, Some("default")).is_err());
        assert!(validate_grant_shape(AppGrantScope::Tenant, Some("t1")).is_ok());
        assert!(validate_grant_shape(AppGrantScope::Tenant, Some("")).is_err());
        assert!(validate_grant_shape(AppGrantScope::Tenant, None).is_err());
    }
}
