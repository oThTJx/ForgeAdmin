use crate::core::ModuleId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DependencyKind {
    Required,
    Optional,
}

#[derive(Debug, Clone)]
pub struct ModuleDependency {
    pub id: ModuleId,
    pub kind: DependencyKind,
}

#[derive(Debug, Clone)]
pub struct ModuleDescriptor {
    pub id: ModuleId,
    pub dependencies: Vec<ModuleDependency>,
}

impl ModuleDescriptor {
    pub fn new(id: impl Into<ModuleId>) -> Self {
        Self {
            id: id.into(),
            dependencies: Vec::new(),
        }
    }

    pub fn depends_on(mut self, id: impl Into<ModuleId>) -> Self {
        self.dependencies.push(ModuleDependency {
            id: id.into(),
            kind: DependencyKind::Required,
        });
        self
    }

    pub fn optionally_depends_on(mut self, id: impl Into<ModuleId>) -> Self {
        self.dependencies.push(ModuleDependency {
            id: id.into(),
            kind: DependencyKind::Optional,
        });
        self
    }
}
