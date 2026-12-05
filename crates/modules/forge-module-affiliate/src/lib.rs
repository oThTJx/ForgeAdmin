//! Affiliate extender module (Plan 2 Task 6).
//!
//! Depends on `forge-module-distribution-api` only — never imports the provider crate.

use forge_kernel::core::ModuleId;
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleRegistrar, ModuleResult,
    ModuleShutdownContext,
};
use forge_module_distribution_api::{DistributionHook, MODULE_ID as DISTRIBUTION_MODULE_ID};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub const MODULE_ID: &str = "forge.module.affiliate";

/// Pure CPS commission policy (`code = "cps"`).
#[derive(Debug, Clone, Copy)]
pub struct CpsRule {
    pub bps: u32,
}

impl DistributionHook for CpsRule {
    fn code(&self) -> &'static str {
        "cps"
    }

    fn priority(&self) -> i32 {
        10
    }

    fn commission_bps(&self, _total_cents: i64, _base_bps: u32) -> u32 {
        self.bps
    }
}

pub struct AffiliateModule {
    rule: CpsRule,
}

impl AffiliateModule {
    pub fn new() -> Self {
        Self {
            rule: CpsRule { bps: 1200 },
        }
    }

    pub fn with_bps(bps: u32) -> Self {
        Self {
            rule: CpsRule { bps },
        }
    }

    pub fn catalog_descriptor() -> ModuleDescriptor {
        ModuleDescriptor::new(MODULE_ID)
            .try_version("0.2.0")
            .expect("0.2.0 semver")
            .depends_on(DISTRIBUTION_MODULE_ID)
            .depends_on_contract(DISTRIBUTION_MODULE_ID, "^0.2")
            .requires("distribution")
    }
}

impl Default for AffiliateModule {
    fn default() -> Self {
        Self::new()
    }
}

forge_kernel::forge_module_registration!(
    MODULE_ID,
    AffiliateModule::catalog_descriptor,
    |_ctx| Ok(Arc::new(AffiliateModule::new()) as Arc<dyn Module>)
);

impl Module for AffiliateModule {
    fn descriptor(&self) -> ModuleDescriptor {
        Self::catalog_descriptor()
    }

    fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        registrar.add_hook::<Arc<dyn DistributionHook>>(Arc::new(self.rule))?;
        Ok(())
    }

    fn initialize<'a>(
        &'a self,
        _: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn shutdown<'a>(
        &'a self,
        _: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

/// Test helper: registers the same `"cps"` code twice (must fail hook install).
pub struct DuplicateCpsModule;

impl Module for DuplicateCpsModule {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new("forge.module.affiliate.dup")
            .try_version("0.2.0")
            .expect("semver")
            .depends_on(DISTRIBUTION_MODULE_ID)
            .requires("distribution")
    }

    fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        registrar.add_hook::<Arc<dyn DistributionHook>>(Arc::new(CpsRule { bps: 1200 }))?;
        registrar.add_hook::<Arc<dyn DistributionHook>>(Arc::new(CpsRule { bps: 1300 }))?;
        Ok(())
    }

    fn initialize<'a>(
        &'a self,
        _: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn shutdown<'a>(
        &'a self,
        _: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}

#[allow(dead_code)]
fn _module_id_typecheck() -> ModuleId {
    ModuleId::new(MODULE_ID)
}
