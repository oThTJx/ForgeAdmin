#[cfg(any(feature = "orders", feature = "crm"))]
use forge_data::Executor;
#[cfg(any(feature = "orders", feature = "crm"))]
use forge_seed::{report, SeedContext, SeedFuture, SeedReport, Seeder};
#[cfg(any(feature = "orders", feature = "crm"))]
use std::sync::Arc;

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
        1
    }

    fn order(&self) -> i32 {
        30
    }

    fn checksum(&self) -> &str {
        "v1-orders-sample-rows"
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
