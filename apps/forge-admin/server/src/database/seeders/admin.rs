use crate::seed::seed_admin;
use forge_auth::{PasswordHasher, UserDirectory};
use forge_module_messaging::InboxStore;
use forge_module_system::SharedCatalog;
use forge_seed::{report, SeedContext, SeedFuture, SeedReport, Seeder};
use std::sync::Arc;

pub struct AdminSeeder {
    pub password: String,
    pub users: Arc<dyn UserDirectory>,
    pub catalog: SharedCatalog,
    pub hasher: Arc<dyn PasswordHasher>,
    pub inbox: Option<Arc<dyn InboxStore>>,
}

impl Seeder for AdminSeeder {
    fn id(&self) -> &'static str {
        "forge.host.admin"
    }

    fn version(&self) -> u64 {
        // v2: RBAC v2 seed marks (`builtin` role, `data_scope` attrs, tenant root
        // department, `root-tenant-b` sample) + idempotent repairs of v1 rows.
        2
    }

    fn order(&self) -> i32 {
        20
    }

    fn checksum(&self) -> &str {
        "v2-admin-rbac-v2-marks"
    }

    fn run<'a>(&'a self, _ctx: &'a SeedContext) -> SeedFuture<'a, SeedReport> {
        Box::pin(async move {
            seed_admin(
                self.users.as_ref(),
                self.catalog.as_ref(),
                self.hasher.as_ref(),
                &self.password,
                self.inbox.as_deref(),
            )
            .await
            .map_err(|e| forge_seed::SeedError::RunFailed {
                id: self.id().into(),
                message: e,
            })?;
            Ok(report(1, 0))
        })
    }
}

/// One-time repair: tenants auto-registered before human naming used their id as
/// the display name. Only the untouched default row is renamed.
pub struct TenantDefaultNameSeeder {
    pub catalog: SharedCatalog,
}

impl Seeder for TenantDefaultNameSeeder {
    fn id(&self) -> &'static str {
        "forge.host.tenant-names"
    }

    fn version(&self) -> u64 {
        1
    }

    fn order(&self) -> i32 {
        25
    }

    fn checksum(&self) -> &str {
        "v1-default-tenant-name"
    }

    fn run<'a>(&'a self, _ctx: &'a SeedContext) -> SeedFuture<'a, SeedReport> {
        Box::pin(async move {
            let repaired =
                forge_module_system::tenant::repair_default_tenant_name(self.catalog.as_ref())
                    .await
                    .map_err(|e| forge_seed::SeedError::RunFailed {
                        id: self.id().into(),
                        message: e,
                    })?;
            Ok(report(0, u64::from(repaired)))
        })
    }
}
