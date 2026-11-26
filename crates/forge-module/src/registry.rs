use crate::contribution::ContributionRegistry;
use crate::descriptor::ModuleDescriptor;
use crate::error::{ModuleError, ModuleResult};
use crate::graph;
use crate::registrar::ModuleRegistrar;
use crate::Module;
use forge_core::ModuleId;
use forge_di::{Container, ContainerBuilder};
use std::collections::HashMap;
use std::sync::Arc;

pub struct ModuleRegistry {
    order: Vec<ModuleId>,
    by_id: HashMap<ModuleId, Arc<dyn Module>>,
}

impl ModuleRegistry {
    pub fn from_modules(modules: Vec<Arc<dyn Module>>) -> ModuleResult<Self> {
        let descriptors: Vec<ModuleDescriptor> =
            modules.iter().map(|m| m.descriptor()).collect();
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

    pub fn reverse_order(&self) -> impl Iterator<Item = &ModuleId> {
        self.order.iter().rev()
    }
}

pub struct BuiltModules {
    pub registry: ModuleRegistry,
    pub container: Container,
    pub contributions: ContributionRegistry,
}
