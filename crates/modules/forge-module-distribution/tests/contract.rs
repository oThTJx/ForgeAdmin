//! Distribution module contribution contract (member network + mall jobs).

use std::sync::Arc;

use forge_admin_runtime::{MemoryAuditLog, SharedAudit};
use forge_assembly::ContributedModule;
use forge_kernel::module::ModuleAppBuilder;
use forge_module_distribution::api::SharedMemberDistribution;
use forge_module_distribution::{
    DistributionModule, MemoryMemberDistribution, COMPONENT_KEY, JOB_ACCRUE_ORDER,
    JOB_REVERSE_ORDER,
};
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleKind, ModuleResult, ModuleShutdownContext,
};
use std::future::Future;
use std::pin::Pin;

#[test]
fn contributes_network_surface_without_cps_resource() {
    let network = SharedMemberDistribution(Arc::new(MemoryMemberDistribution::new()));
    let audit: SharedAudit = MemoryAuditLog::shared();
    let module = DistributionModule::new(network, audit, false, true, None);
    let contrib = module.contribute().expect("contributions");

    assert!(contrib.resources.resources.is_empty());
    assert!(contrib.providers.providers.is_empty());
    assert!(contrib.capabilities.is_empty());
    assert!(contrib
        .menus
        .seeds
        .iter()
        .any(|m| m.component_key.as_deref() == Some(COMPONENT_KEY)));
    assert!(contrib
        .permissions
        .codes
        .iter()
        .any(|c| c == "distribution.access"));
    assert!(contrib
        .permissions
        .codes
        .iter()
        .any(|c| c == "distribution.manage"));
    assert!(!contrib
        .permissions
        .codes
        .iter()
        .any(|c| c.starts_with("distribution.plan.")));

    let job_names: Vec<_> = contrib
        .jobs
        .entries
        .iter()
        .map(|j| j.definition.name.as_str())
        .collect();
    assert!(job_names.contains(&JOB_ACCRUE_ORDER));
    assert!(job_names.contains(&JOB_REVERSE_ORDER));
}

#[test]
fn typed_build_wires_with_mall_seams() {
    struct CommerceHostStub;

    impl Module for CommerceHostStub {
        fn descriptor(&self) -> ModuleDescriptor {
            ModuleDescriptor::new("forge.module.mall")
                .module_kind(ModuleKind::App)
                .provides("commerce.order_settled")
                .provides("commerce.order_refunded")
        }

        fn initialize<'a>(
            &'a self,
            _ctx: &'a ModuleInitContext,
        ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
            Box::pin(async { Ok(()) })
        }

        fn shutdown<'a>(
            &'a self,
            _ctx: &'a ModuleShutdownContext,
        ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
            Box::pin(async { Ok(()) })
        }
    }

    let network = SharedMemberDistribution(Arc::new(MemoryMemberDistribution::new()));
    let audit: SharedAudit = MemoryAuditLog::shared();
    let module =
        forge_module_distribution::build(network, audit, false, false, None).expect("typed build");
    let _ = ModuleAppBuilder::new()
        .module(CommerceHostStub)
        .module_arc(module)
        .build()
        .expect("lifecycle build");
}

#[test]
fn catalog_module_id_stable() {
    assert_eq!(
        DistributionModule::catalog_descriptor().id.as_str(),
        "forge.module.distribution"
    );
}
