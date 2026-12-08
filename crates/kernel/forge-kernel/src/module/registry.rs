use super::descriptor::ModuleDescriptor;
use super::error::{ModuleError, ModuleResult};
use super::graph;
use super::Module;
use crate::core::ModuleId;
use std::collections::HashMap;
use std::sync::Arc;

pub struct ModuleRegistry {
    order: Vec<ModuleId>,
    by_id: HashMap<ModuleId, Arc<dyn Module>>,
}

impl ModuleRegistry {
    pub fn from_modules(modules: Vec<Arc<dyn Module>>) -> ModuleResult<Self> {
        let descriptors: Vec<ModuleDescriptor> = modules.iter().map(|m| m.descriptor()).collect();
        for d in &descriptors {
            d.validate()?;
        }
        let order = graph::topological_order(&descriptors)?;
        let mut by_id = HashMap::new();
        for m in &modules {
            let id = m.descriptor().id;
            if by_id.insert(id.clone(), m.clone()).is_some() {
                return Err(ModuleError::DuplicateModule(id));
            }
        }
        Ok(Self { order, by_id })
    }

    pub fn order(&self) -> &[ModuleId] {
        &self.order
    }

    pub fn get(&self, id: &ModuleId) -> Option<&Arc<dyn Module>> {
        self.by_id.get(id)
    }
}
