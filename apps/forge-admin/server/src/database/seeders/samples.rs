use forge_auth::{PasswordHasher, UserDirectory};
#[cfg(any(feature = "orders", feature = "crm"))]
use forge_data::Executor;
use forge_module_system::SharedCatalog;
use forge_seed::{report, SeedContext, SeedFuture, SeedReport, Seeder};
use std::sync::Arc;

/// Host sample: `tenant_b_admin` with attr `tenant=tenant-b` (FORGE_SEED_SAMPLES).
pub struct TenantHostSampleSeeder {
    pub password: String,
    pub users: Arc<dyn UserDirectory>,
    pub catalog: SharedCatalog,
    pub hasher: Arc<dyn PasswordHasher>,
}

impl Seeder for TenantHostSampleSeeder {
    fn id(&self) -> &'static str {
        "forge.host.tenant-sample"
    }

    fn version(&self) -> u64 {
        // v2: the sample lives in its own tenant root (`root-tenant-b`).
        2
    }

    fn order(&self) -> i32 {
        25
    }

    fn checksum(&self) -> &str {
        "v2-tenant-b-root-dept"
    }

    fn run<'a>(&'a self, _ctx: &'a SeedContext) -> SeedFuture<'a, SeedReport> {
        Box::pin(async move {
            crate::seed::seed_tenant_sample_user(
                self.users.as_ref(),
                self.catalog.as_ref(),
                self.hasher.as_ref(),
                &self.password,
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

#[cfg(feature = "orders")]
pub struct OrdersSampleSeeder {
    pub db: Arc<dyn Executor>,
}

#[cfg(feature = "orders")]
impl Seeder for OrdersSampleSeeder {
    fn id(&self) -> &'static str {
        "forge.module.orders.sample"
    }

    fn version(&self) -> u64 {
        2
    }

    fn order(&self) -> i32 {
        30
    }

    fn checksum(&self) -> &str {
        "v2-orders-two-tenant-sample-rows"
    }

    fn run<'a>(&'a self, _ctx: &'a SeedContext) -> SeedFuture<'a, SeedReport> {
        Box::pin(async move {
            forge_module_orders::seed_sample(self.db.as_ref())
                .await
                .map_err(|e| forge_seed::SeedError::RunFailed {
                    id: self.id().into(),
                    message: e,
                })?;
            Ok(report(1, 0))
        })
    }
}

#[cfg(feature = "crm")]
pub struct CrmSampleSeeder {
    pub db: Arc<dyn Executor>,
}

#[cfg(feature = "crm")]
impl Seeder for CrmSampleSeeder {
    fn id(&self) -> &'static str {
        "forge.module.crm.sample"
    }

    fn version(&self) -> u64 {
        1
    }

    fn order(&self) -> i32 {
        40
    }

    fn checksum(&self) -> &str {
        "v1-crm-sample-rows"
    }

    fn run<'a>(&'a self, _ctx: &'a SeedContext) -> SeedFuture<'a, SeedReport> {
        Box::pin(async move {
            forge_module_crm::seed_sample(self.db.as_ref())
                .await
                .map_err(|e| forge_seed::SeedError::RunFailed {
                    id: self.id().into(),
                    message: e,
                })?;
            Ok(report(1, 0))
        })
    }
}

// Placeholders so `mod samples` always compiles when features are off.
#[cfg(not(feature = "orders"))]
pub struct OrdersSampleSeeder;
#[cfg(not(feature = "crm"))]
pub struct CrmSampleSeeder;
