use super::contribution::ContributionRegistry;
use super::descriptor::ModuleDescriptor;
use super::error::{ModuleError, ModuleResult};
use super::graph;
use super::registrar::ModuleRegistrar;
use super::Module;
use crate::core::ModuleId;
use crate::di::ContainerBuilder;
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

    pub fn register_all(
        &self,
        services: &mut ContainerBuilder,
        contributions: &mut ContributionRegistry,
    ) -> ModuleResult<()> {
        for id in &self.order {
            let module = self.by_id.get(id).expect("ordered id present");
            let mut registrar = ModuleRegistrar {
                services,
                contributions,
            };
            module.register(&mut registrar).map_err(|e| match e {
                ModuleError::Register { .. } => e,
                other => ModuleError::Register {
                    module: id.clone(),
                    message: other.to_string(),
                },
            })?;
        }
        Ok(())
    }
}
