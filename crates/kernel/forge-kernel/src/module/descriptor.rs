use crate::core::ModuleId;
use crate::module::error::{ModuleError, ModuleResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DependencyKind {
    Required,
    Optional,
}

/// Plan 2 alias for [`DependencyKind`].
pub type ModuleDependencyKind = DependencyKind;

#[derive(Debug, Clone)]
pub struct ModuleDependency {
    pub id: ModuleId,
    pub kind: DependencyKind,
    /// Optional semver requirement against the provider `-api` contract_version.
    pub contract_req: Option<String>,
}

/// Stable seam name (e.g. `auth`, `admin.runtime`, `jobs.queue`).
pub type SeamName = String;

/// Module contract surface (Seams + deps). Capability ids are **not** listed here;
/// ownership is derived from the ModuleId that registered a CapabilityContribution.
#[derive(Debug, Clone)]
pub struct ModuleDescriptor {
    pub id: ModuleId,
    pub version: semver::Version,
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
            version: semver::Version::new(0, 1, 0),
            dependencies: Vec::new(),
            provides: Vec::new(),
            requires: Vec::new(),
        }
    }

    /// Set a pre-validated semantic version.
    pub fn version(mut self, version: semver::Version) -> Self {
        self.version = version;
        self
    }

    /// Parse and set a semantic version string. Invalid input fails closed.
    pub fn try_version(mut self, version: &str) -> ModuleResult<Self> {
        self.version = semver::Version::parse(version).map_err(|e| ModuleError::InvalidVersion {
            module: self.id.clone(),
            version: version.to_string(),
            message: e.to_string(),
        })?;
        Ok(self)
    }

    /// Kernel-generic validation (no Capability catalog / forge-contracts link).
    pub fn validate(&self) -> ModuleResult<()> {
        // `semver::Version` is always structurally valid; keep this hook for
        // future Module/Seam contract checks without Capability re-declaration.
        if self.id.as_str().trim().is_empty() {
            return Err(ModuleError::Message(
                "module descriptor id must not be empty".into(),
            ));
        }
        Ok(())
    }

    pub fn depends_on(mut self, id: impl Into<ModuleId>) -> Self {
        self.dependencies.push(ModuleDependency {
            id: id.into(),
            kind: DependencyKind::Required,
            contract_req: None,
        });
        self
    }

    pub fn optionally_depends_on(mut self, id: impl Into<ModuleId>) -> Self {
        self.dependencies.push(ModuleDependency {
            id: id.into(),
            kind: DependencyKind::Optional,
            contract_req: None,
        });
        self
    }

    /// Required dependency with an `-api` contract version requirement.
    pub fn depends_on_contract(
        mut self,
        id: impl Into<ModuleId>,
        req: impl Into<String>,
    ) -> Self {
        self.dependencies.push(ModuleDependency {
            id: id.into(),
            kind: DependencyKind::Required,
            contract_req: Some(req.into()),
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
