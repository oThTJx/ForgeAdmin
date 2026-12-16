//! Entitlement change propagation (ADR-030 §6.3).
//!
//! One path for "tenant products changed" and "product app set changed": revoke
//! the sessions of every member whose view may have changed and drop the shell
//! cache. Tenant updates and product edits must not duplicate this.
//!
//! The authority itself is derived (roles → menus → products): no stored
//! entitlement row needs rewriting, only the sessions and caches that observed
//! the old assignment.

use crate::catalog::CatalogStore;
use crate::ShellResolver;
use std::collections::BTreeSet;

pub struct EntitlementSync<'a> {
    pub catalog: &'a dyn CatalogStore,
    pub users: &'a dyn forge_auth::UserDirectory,
    pub inv: &'a dyn forge_kernel::core::SessionInvalidation,
    pub shell_resolver: &'a ShellResolver,
}

impl EntitlementSync<'_> {
    /// Recompute one tenant's entitlement and propagate the change.
    pub async fn sync_tenant(&self, tenant_id: &str) -> Result<(), String> {
        self.revoke_members(tenant_id).await
    }

    /// Every tenant assigned `product_id` observes the product's new app set.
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

    /// Revoke every member session of `tenant_id` and drop the tenant's shell.
    ///
    /// The whole membership is the affected set: a product change reaches the
    /// members' menu ceiling, their product candidates and their features, and
    /// none of that is readable from the assignment rows alone. Platform roots
    /// hold no membership and are skipped.
    pub async fn revoke_members(&self, tenant_id: &str) -> Result<(), String> {
        let affected: BTreeSet<String> = self
            .catalog
            .list_memberships_for_tenant(tenant_id.to_string())
            .await?
            .into_iter()
            .map(|membership| membership.user_id)
            .collect();
        for user_id in affected {
            if let Some(account) = self
                .users
                .find_by_id(&user_id)
                .await
                .map_err(|e| e.to_string())?
            {
                if !crate::tenant::is_super_admin(&account) {
                    let _ = self.inv.bump_perm_version(&account.id).await;
                    let _ = self.inv.revoke_user_sessions(&account.id).await;
                }
            }
        }
        self.shell_resolver.invalidate_tenant(tenant_id);
        Ok(())
    }
}
