//! Profile module catalog: `module_id → descriptor` (and enable checks).
//!
//! Descriptors come only from the Module implementations (single source).

use forge_compose::ResolvedProfile;
use forge_kernel::module::{Module, ModuleDescriptor};
use forge_module_storage::StorageModule;
use forge_module_system::SystemModule;
use forge_module_task::TaskModule;

/// Descriptor lookup used by `forge_compose::preflight_seams` and docs.
pub fn describe(module_id: &str) -> Option<ModuleDescriptor> {
    match module_id {
        forge_module_system::MODULE_ID => Some(SystemModule.descriptor()),
        forge_module_task::MODULE_ID => Some(TaskModule.descriptor()),
        forge_module_storage::MODULE_ID => Some(StorageModule.descriptor()),
        #[cfg(feature = "orders")]
        forge_module_orders::MODULE_ID => {
            Some(forge_module_orders::OrdersModule::catalog_descriptor())
        }
        #[cfg(feature = "crm")]
        forge_module_crm::MODULE_ID => Some(forge_module_crm::CrmModule::catalog_descriptor()),
        _ => None,
    }
}

pub fn enabled(resolved: &ResolvedProfile, module_id: &str) -> bool {
    resolved.modules.iter().any(|row| row.module == module_id)
}

/// Fail closed when the resolved profile asks for a module the binary omitted.
pub fn require_feature(resolved: &ResolvedProfile) -> Result<(), String> {
    if enabled(resolved, "forge.module.orders") {
        #[cfg(not(feature = "orders"))]
        {
            return Err(
                "profile enables forge.module.orders but forge-admin-server was built without `--features orders`"
                    .into(),
            );
        }
    }
    if enabled(resolved, "forge.module.crm") {
        #[cfg(not(feature = "crm"))]
        {
            return Err(
                "profile enables forge.module.crm but forge-admin-server was built without `--features crm`"
                    .into(),
            );
        }
    }
    let _ = resolved;
    Ok(())
}
