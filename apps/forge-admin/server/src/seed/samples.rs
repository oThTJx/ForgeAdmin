use forge_auth::{PasswordHasher, UserDirectory};
#[cfg(feature = "crm")]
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
        // v3: drop a stray `*` permission on the sample account once (wildcard
        // belongs to `is_super_admin` only).
        3
    }

    fn order(&self) -> i32 {
        25
    }

    fn checksum(&self) -> &str {
        "v3-single-admin-no-wildcard"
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

#[cfg(feature = "crm")]
pub struct CrmSampleSeeder {
    pub db: Arc<dyn Executor>,
    pub catalog: forge_module_system::SharedCatalog,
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
            use forge_kernel::core::{
                with_tenant, with_tenant_product, TenantContext, TenantId, TenantProductScope,
            };

            let products = self
                .catalog
                .list_products()
                .await
                .map_err(|e| forge_seed::SeedError::RunFailed {
                    id: self.id().into(),
                    message: e,
                })?;
            let product_id = products
                .first()
                .map(|product| product.id.clone())
                .ok_or_else(|| forge_seed::SeedError::RunFailed {
                    id: self.id().into(),
                    message: "crm sample requires a product catalog entry".into(),
                })?;
            for tenant in ["default", "tenant-b"] {
                let tenant_id = TenantId::new(tenant).map_err(|e| {
                    forge_seed::SeedError::RunFailed {
                        id: self.id().into(),
                        message: e.to_string(),
                    }
                })?;
                let product_instance = format!("{tenant}:{product_id}");
                let scope = TenantProductScope {
                    tenant_id: tenant_id.clone(),
                    tenant_product_id: product_instance.clone(),
                };
                with_tenant(
                    TenantContext::Tenant(tenant_id),
                    with_tenant_product(
                        scope,
                        forge_module_crm::seed_sample(
                            self.db.as_ref(),
                            tenant,
                            &product_instance,
                        ),
                    ),
                )
                .await
                .map_err(|e| forge_seed::SeedError::RunFailed {
                    id: self.id().into(),
                    message: e,
                })?;
            }
            Ok(report(1, 0))
        })
    }
}

// Placeholder so `mod samples` always compiles when the crm feature is off.
#[cfg(not(feature = "crm"))]
pub struct CrmSampleSeeder;
