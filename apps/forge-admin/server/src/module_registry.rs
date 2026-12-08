//! Feature-gated explicit Module registry for the product host.

use forge_kernel::module::{ModuleRegistrationEntry, ModuleResult};
use forge_kernel::module::Module;
use std::sync::Arc;

macro_rules! entry {
    ($id:literal, $module:ident) => {
        ModuleRegistrationEntry {
            id: $id,
            descriptor: $module::__forge_module_registration::descriptor,
            build: $module::__forge_module_registration::build,
        }
    };
}

pub fn entry(id: &str) -> Option<ModuleRegistrationEntry> {
    match id {
        "forge.module.system" => Some(entry!("forge.module.system", forge_module_system)),
        "forge.module.task" => Some(entry!("forge.module.task", forge_module_task)),
        "forge.module.storage" => Some(entry!("forge.module.storage", forge_module_storage)),
        "forge.module.messaging" => {
            Some(entry!("forge.module.messaging", forge_module_messaging))
        }
        "forge.module.integrations" => Some(entry!(
            "forge.module.integrations",
            forge_module_integrations
        )),
        #[cfg(feature = "orders")]
        "forge.module.orders" => Some(entry!("forge.module.orders", forge_module_orders)),
        #[cfg(feature = "crm")]
        "forge.module.crm" => Some(entry!("forge.module.crm", forge_module_crm)),
        #[cfg(feature = "member")]
        "forge.module.member" => Some(entry!("forge.module.member", forge_module_member)),
        #[cfg(feature = "module-distribution")]
        "forge.module.distribution" => Some(entry!(
            "forge.module.distribution",
            forge_module_distribution
        )),
        #[cfg(feature = "module-mall")]
        "forge.module.mall" => Some(entry!("forge.module.mall", forge_module_mall)),
        #[cfg(feature = "module-affiliate")]
        "forge.module.affiliate" => Some(entry!(
            "forge.module.affiliate",
            forge_module_affiliate
        )),
        #[cfg(feature = "module-case-analysis")]
        "forge.module.case_analysis" => Some(entry!(
            "forge.module.case_analysis",
            forge_module_case_analysis
        )),
        #[cfg(feature = "profile-health")]
        "forge.module.health" => Some(entry!("forge.module.health", forge_module_health)),
        #[cfg(feature = "profile-worker")]
        "forge.module.worker" => Some(entry!("forge.module.worker", forge_module_worker)),
        _ => None,
    }
}

pub fn ids() -> Vec<&'static str> {
    let mut ids = vec![
        "forge.module.system",
        "forge.module.task",
        "forge.module.storage",
        "forge.module.messaging",
        "forge.module.integrations",
    ];
    #[cfg(feature = "orders")]
    ids.push("forge.module.orders");
    #[cfg(feature = "crm")]
    ids.push("forge.module.crm");
    #[cfg(feature = "member")]
    ids.push("forge.module.member");
    #[cfg(feature = "module-distribution")]
    ids.push("forge.module.distribution");
    #[cfg(feature = "module-mall")]
    ids.push("forge.module.mall");
    #[cfg(feature = "module-affiliate")]
    ids.push("forge.module.affiliate");
    #[cfg(feature = "module-case-analysis")]
    ids.push("forge.module.case_analysis");
    #[cfg(feature = "profile-health")]
    ids.push("forge.module.health");
    #[cfg(feature = "profile-worker")]
    ids.push("forge.module.worker");
    ids.sort_unstable();
    ids
}

pub fn build(
    id: &str,
    ctx: &forge_kernel::module::ModuleBuildContext,
) -> ModuleResult<Arc<dyn Module>> {
    entry(id)
        .ok_or_else(|| {
            forge_kernel::module::ModuleError::Message(format!(
                "module not compiled: {id}"
            ))
        })
        .map(|entry| (entry.build)(ctx))?
}
