//! Profile module catalog: `module_id → descriptor` (and enable checks).
//!
//! Descriptors come only from the explicit feature-gated Module registry.

use forge_compose::ResolvedProfile;
use forge_kernel::module::ModuleDescriptor;

/// Descriptor lookup used by `forge_compose::preflight_seams` and docs.
pub fn describe(module_id: &str) -> Option<ModuleDescriptor> {
    crate::module_registry::entry(module_id).map(|entry| (entry.descriptor)())
}

pub fn enabled(resolved: &ResolvedProfile, module_id: &str) -> bool {
    resolved
        .modules
        .iter()
        .any(|row| row.enable && row.module == module_id)
}

/// Fail closed when the resolved profile asks for a module the binary omitted.
pub fn require_feature(resolved: &ResolvedProfile) -> Result<(), String> {
    for row in &resolved.modules {
        if !row.enable {
            continue;
        }
        if crate::module_registry::entry(&row.module).is_none() {
            return Err(format!("module not compiled: {}", row.module));
        }
    }
    Ok(())
}
