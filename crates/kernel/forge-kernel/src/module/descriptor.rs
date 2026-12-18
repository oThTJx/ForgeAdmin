use crate::core::ModuleId;
use crate::module::error::{ModuleError, ModuleResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DependencyKind {
    Required,
    Optional,
}

/// Product identity for a Module (ADR-030). Subordinate descriptor metadata —
/// not a sixth top-level noun. Default is `Internal` so an unannotated module
/// is never advertised as a product.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ModuleKind {
    Platform,
    App,
    Hosted,
    #[default]
    Internal,
}

impl ModuleKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Platform => "platform",
            Self::App => "app",
            Self::Hosted => "hosted",
            Self::Internal => "internal",
        }
    }
}

impl std::fmt::Display for ModuleKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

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
    /// Product kind (Platform / App / Hosted / Internal). Defaults to Internal.
    pub module_kind: ModuleKind,
    /// Host module ids. Non-empty only for [`ModuleKind::Hosted`].
    pub hosts: Vec<ModuleId>,
}

impl ModuleDescriptor {
    pub fn new(id: impl Into<ModuleId>) -> Self {
        Self {
            id: id.into(),
            version: semver::Version::new(0, 1, 0),
            dependencies: Vec::new(),
            provides: Vec::new(),
            requires: Vec::new(),
            module_kind: ModuleKind::Internal,
            hosts: Vec::new(),
        }
    }

    pub fn module_kind(mut self, kind: ModuleKind) -> Self {
        self.module_kind = kind;
        self
    }

    /// Declare one or more host modules (Hosted only). Cleared/replaced on each call.
    pub fn hosted_by(mut self, hosts: impl IntoIterator<Item = impl Into<ModuleId>>) -> Self {
        self.hosts = hosts.into_iter().map(Into::into).collect();
        self
    }

    /// Set a pre-validated semantic version.
    pub fn version(mut self, version: semver::Version) -> Self {
        self.version = version;
        self
    }

    /// Parse and set a semantic version string. Invalid input fails closed.
    pub fn try_version(mut self, version: &str) -> ModuleResult<Self> {
        self.version =
            semver::Version::parse(version).map_err(|e| ModuleError::InvalidVersion {
                module: self.id.clone(),
                version: version.to_string(),
                message: e.to_string(),
            })?;
        Ok(self)
    }

    /// Kernel-generic validation (no Capability catalog / forge-contracts link).
    ///
    /// Enforces ADR-030 R1: Hosted declares 1..N hosts; every other kind has
    /// none; a host is not self.
    pub fn validate(&self) -> ModuleResult<()> {
        if self.id.as_str().trim().is_empty() {
            return Err(ModuleError::Message(
                "module descriptor id must not be empty".into(),
            ));
        }
        match self.module_kind {
            ModuleKind::Hosted => {
                if self.hosts.is_empty() {
                    return Err(ModuleError::HostedMissingHosts {
                        module: self.id.clone(),
                    });
                }
                if self.hosts.iter().any(|h| h == &self.id) {
                    return Err(ModuleError::HostedSelfHost {
                        module: self.id.clone(),
                    });
                }
            }
            ModuleKind::Platform | ModuleKind::App | ModuleKind::Internal => {
                if !self.hosts.is_empty() {
                    return Err(ModuleError::HostsOnNonHosted {
                        module: self.id.clone(),
                    });
                }
            }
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
    pub fn depends_on_contract(mut self, id: impl Into<ModuleId>, req: impl Into<String>) -> Self {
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
