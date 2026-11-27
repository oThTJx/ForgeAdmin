use crate::policy::PermissionPolicy;
use crate::provider::AdminRuntime;
use crate::resource::ResourceDefinition;
use std::sync::Arc;

/// Module contribution type — Capability-side only (ADR-004/008).
#[derive(Default)]
pub struct AdminContribution {
    pub definitions: Vec<ResourceDefinition>,
}

impl AdminContribution {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn resource(mut self, def: ResourceDefinition) -> Self {
        self.definitions.push(def);
        self
    }

    pub fn merge(mut self, other: AdminContribution) -> Self {
        self.definitions.extend(other.definitions);
        self
    }

    /// Build a runtime with [`PermissionPolicy`] and caller-supplied providers by resource id.
    pub fn into_runtime_with(
        self,
        providers: impl IntoIterator<Item = (String, Arc<dyn crate::provider::ResourceDataProvider>)>,
    ) -> AdminRuntime<PermissionPolicy> {
        let mut runtime = AdminRuntime::new(PermissionPolicy::new());
        let mut map: std::collections::HashMap<_, _> = providers.into_iter().collect();
        for def in self.definitions {
            let id = def.id.clone();
            if let Some(provider) = map.remove(&id) {
                runtime.register(def, provider);
            }
        }
        runtime
    }
}
