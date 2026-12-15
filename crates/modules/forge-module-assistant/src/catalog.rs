//! Catalog / preflight descriptor for `forge.module.assistant`.

use forge_kernel::module::ModuleDescriptor;

use crate::MODULE_ID;

/// Descriptor used by Host catalog `describe` and Module contribution.
pub fn catalog_descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(MODULE_ID)
        .try_version(env!("CARGO_PKG_VERSION"))
        .expect("CARGO_PKG_VERSION must be valid semver")
        .module_kind(forge_kernel::module::ModuleKind::Platform)
        .depends_on(forge_module_ai_api::MODULE_ID)
        .depends_on_contract(forge_module_ai_api::MODULE_ID, "^0.1")
        .requires("ai.model_gateway")
        .provides("ai.assistant")
}
