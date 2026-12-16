//! Entitlement change propagation (ADR-030 §4.5 / §6.3).
//!
//! One path for "tenant products changed" and "product app set changed":
//! prune out-of-entitlement tenant grants, revoke affected member sessions, and
//! drop the shell cache. Tenant updates and product edits must not duplicate this.

use crate::app_catalog::AppCatalog;
use crate::catalog::{AppGrantRecord, CatalogStore};
use crate::product_catalog::ProductCatalog;
use crate::tenant::TenantScope;
use crate::ShellResolver;
use std::collections::BTreeSet;

pub struct EntitlementSync<'a> {
    pub catalog: &'a dyn CatalogStore,
    pub apps: &'a AppCatalog,
    pub products: &'a ProductCatalog,
    pub scope: &'a TenantScope,
    pub users: &'a dyn forge_auth::UserDirectory,
    pub inv: &'a dyn forge_kernel::core::SessionInvalidation,
    pub shell_resolver: &'a ShellResolver,
}

impl EntitlementSync<'_> {
    /// Recompute one tenant's entitlement and propagate the change.
    pub async fn sync_tenant(&self, tenant_id: &str) -> Result<(), String> {
        let product_ids = self
            .catalog
            .list_tenant_products(tenant_id.to_string())
            .await?;
        let entitled = self.products.entitled(&product_ids, self.scope, self.apps);
        let removed = self
            .catalog
            .prune_tenant_grants(tenant_id.to_string(), entitled.into_iter().collect())
            .await?;
        self.revoke_removed(tenant_id, removed).await
    }

    /// Every tenant assigned `product_id` loses apps the product no longer grants.
    pub async fn sync_product(&self, product_id: &str) -> Result<(), String> {
        let tenants: BTreeSet<String> = self
            .catalog
            .list_all_tenant_products()
            .await?
            .into_iter()
            .filter(|(_, product)| product == product_id)
            .map(|(tenant, _)| tenant)
            .collect();
        for tenant in tenants {
            self.sync_tenant(&tenant).await?;
        }
        Ok(())
    }

    /// Revoke sessions for removed grant holders and every tenant member.
    ///
    /// Members matter because a user may hold only a deployment-scope grant for
    /// a removed app; no tenant grant row exists to prune them.
    pub async fn revoke_removed(
        &self,
        tenant_id: &str,
        removed: Vec<AppGrantRecord>,
    ) -> Result<(), String> {
        let mut affected: BTreeSet<String> =
            removed.into_iter().map(|grant| grant.user_id).collect();
        affected.extend(
            self.catalog
                .list_memberships_for_tenant(tenant_id.to_string())
                .await?
                .into_iter()
                .map(|membership| membership.user_id),
        );
        for user_id in affected {
            if let Some(account) = self.users.find_by_id(&user_id).await.map_err(|e| e.to_string())? {
                if !crate::tenant::is_platform_admin(&account) {
                    let _ = self.inv.bump_perm_version(&account.id).await;
                    let _ = self.inv.revoke_user_sessions(&account.id).await;
                }
            }
        }
        self.shell_resolver.invalidate_tenant(tenant_id);
        Ok(())
    }
}
