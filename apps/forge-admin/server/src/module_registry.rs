//! Feature-gated explicit Module registry for the product host.

use crate::host_services::HostServices;
use forge_assembly::ContributedModule;
use forge_kernel::module::{ModuleDescriptor, ModuleResult};
use std::sync::Arc;

mod generated {
    include!("module_registry.generated.rs");
}

#[derive(Clone, Copy)]
pub enum ModuleBuild {
    Host(fn(&HostServices) -> ModuleResult<Arc<dyn ContributedModule>>),
    Hostless(fn() -> ModuleResult<Arc<dyn ContributedModule>>),
}

#[derive(Clone, Copy)]
pub struct ModuleEntry {
    pub id: &'static str,
    pub descriptor: fn() -> ModuleDescriptor,
    pub build: ModuleBuild,
}

pub fn entry(id: &str) -> Option<&'static ModuleEntry> {
    generated::ENTRIES.iter().find(|row| row.id == id)
}

pub fn ids() -> Vec<&'static str> {
    let mut ids: Vec<&'static str> = generated::ENTRIES.iter().map(|row| row.id).collect();
    ids.sort_unstable();
    ids
}

pub fn build(id: &str, host: &HostServices) -> ModuleResult<Arc<dyn ContributedModule>> {
    let entry = entry(id).ok_or_else(|| {
        forge_kernel::module::ModuleError::Message(format!("module not compiled: {id}"))
    })?;
    match entry.build {
        ModuleBuild::Host(build) => build(host),
        ModuleBuild::Hostless(build) => build(),
    }
}
