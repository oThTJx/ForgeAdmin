//! Profile module catalog: `module_id → descriptor` (and enable checks).
//!
//! Descriptors come only from link-time Module registrations (single source).

use forge_compose::ResolvedProfile;
use forge_kernel::module::{compiled, ModuleDescriptor};

/// Force-link Module crates so `inventory` submissions are collected into this binary.
fn link_compiled_modules() {
    let _ = (
        forge_module_system::MODULE_ID,
        forge_module_task::MODULE_ID,
        forge_module_storage::MODULE_ID,
        forge_module_messaging::MODULE_ID,
        forge_module_integrations::MODULE_ID,
    );
    #[cfg(feature = "member")]
    let _ = forge_module_member::MODULE_ID;
    #[cfg(feature = "orders")]
    let _ = forge_module_orders::MODULE_ID;
    #[cfg(feature = "crm")]
    let _ = forge_module_crm::MODULE_ID;
    #[cfg(feature = "module-distribution")]
    let _ = forge_module_distribution::DISTRIBUTION_MODULE_ID;
    #[cfg(feature = "module-mall")]
    let _ = forge_module_mall::MODULE_ID;
    #[cfg(feature = "module-affiliate")]
    let _ = forge_module_affiliate::MODULE_ID;
    #[cfg(feature = "module-case-analysis")]
    let _ = forge_module_case_analysis::MODULE_ID;
    #[cfg(feature = "profile-health")]
    let _ = forge_module_health::MODULE_ID;
    #[cfg(feature = "profile-worker")]
    let _ = forge_module_worker::MODULE_ID;
}

/// Descriptor lookup used by `forge_compose::preflight_seams` and docs.
pub fn describe(module_id: &str) -> Option<ModuleDescriptor> {
    link_compiled_modules();
    compiled(module_id).map(|entry| (entry.descriptor)())
}

pub fn enabled(resolved: &ResolvedProfile, module_id: &str) -> bool {
    resolved
        .modules
        .iter()
        .any(|row| row.enable && row.module == module_id)
}

/// Fail closed when the resolved profile asks for a module the binary omitted.
pub fn require_feature(resolved: &ResolvedProfile) -> Result<(), String> {
    link_compiled_modules();
    for row in &resolved.modules {
        if !row.enable {
            continue;
        }
        if compiled(&row.module).is_none() {
            return Err(format!("module not compiled: {}", row.module));
        }
    }
    Ok(())
}
