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

/// Stable seam name (e.g. `auth`, `admin.runtime`, `jobs.queue`).
pub type SeamName = String;

#[derive(Debug, Clone)]
pub struct ModuleDescriptor {
    pub id: ModuleId,
    pub version: String,
    pub dependencies: Vec<ModuleDependency>,
    /// Seams this module provides after `register`.
    pub provides: Vec<SeamName>,
    /// Seams that must exist before this module can activate.
    pub requires: Vec<SeamName>,
}

impl ModuleDescriptor {
    pub fn new(id: impl Into<ModuleId>) -> Self {
        Self {
            id: id.into(),
            version: "0.1.0".into(),
            dependencies: Vec::new(),
            provides: Vec::new(),
            requires: Vec::new(),
        }
    }

    pub fn version(mut self, version: impl Into<String>) -> Self {
        self.version = version.into();
        self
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

    pub fn provides(mut self, seam: impl Into<SeamName>) -> Self {
        self.provides.push(seam.into());
        self
    }

    pub fn requires(mut self, seam: impl Into<SeamName>) -> Self {
        self.requires.push(seam.into());
        self
    }
}
