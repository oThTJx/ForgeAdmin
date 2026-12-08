//! Feature-gated explicit Module registry for the product host.

use forge_assembly::ContributedModule;
use forge_kernel::module::{ModuleBuildContext, ModuleDescriptor, ModuleResult};
use std::sync::Arc;

mod generated {
    include!("module_registry.generated.rs");
}

#[derive(Clone, Copy)]
pub struct ModuleEntry {
    pub id: &'static str,
    pub descriptor: fn() -> ModuleDescriptor,
    pub build: fn(&ModuleBuildContext) -> ModuleResult<Arc<dyn ContributedModule>>,
}

pub fn entry(id: &str) -> Option<&'static ModuleEntry> {
    generated::ENTRIES.iter().find(|row| row.id == id)
}

pub fn ids() -> Vec<&'static str> {
    let mut ids: Vec<&'static str> = generated::ENTRIES.iter().map(|row| row.id).collect();
    ids.sort_unstable();
    ids
}

pub fn build(id: &str, ctx: &ModuleBuildContext) -> ModuleResult<Arc<dyn ContributedModule>> {
    entry(id)
        .ok_or_else(|| {
            forge_kernel::module::ModuleError::Message(format!("module not compiled: {id}"))
        })
        .map(|entry| (entry.build)(ctx))?
}
