//! Profile module catalog: `module_id → descriptor` (and enable checks).
//!
//! Instantiation of modules that need providers (orders/crm) stays in `host.rs`
//! because factories require live DB-backed providers; this catalog owns the
//! seam preflight map for every module the Admin profile may load.

use forge_admin_storage::StorageModule;
use forge_admin_system::SystemModule;
use forge_admin_task::TaskModule;
use forge_compose::ResolvedProfile;
use forge_kernel::module::{Module, ModuleDescriptor}; // Module for .descriptor()

/// Descriptor lookup used by `forge_compose::preflight_seams`.
pub fn describe(module_id: &str) -> Option<ModuleDescriptor> {
    match module_id {
        forge_admin_system::MODULE_ID => Some(SystemModule.descriptor()),
        forge_admin_task::MODULE_ID => Some(TaskModule.descriptor()),
        forge_admin_storage::MODULE_ID => Some(StorageModule.descriptor()),
        #[cfg(feature = "orders")]
        forge_admin_orders::MODULE_ID => Some(
            ModuleDescriptor::new(forge_admin_orders::MODULE_ID)
                .provides("biz.orders")
                .requires("admin.system"),
        ),
        #[cfg(feature = "crm")]
        forge_admin_crm::MODULE_ID => Some(
            ModuleDescriptor::new(forge_admin_crm::MODULE_ID)
                .provides("biz.crm")
                .requires("admin.system"),
        ),
        _ => None,
    }
}

pub fn enabled(resolved: &ResolvedProfile, module_id: &str) -> bool {
    resolved.modules.iter().any(|row| row.module == module_id)
}
