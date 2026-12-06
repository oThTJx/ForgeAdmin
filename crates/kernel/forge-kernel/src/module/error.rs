use crate::core::ModuleId;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ModuleError {
    #[error("duplicate module id: {0}")]
    DuplicateModule(ModuleId),

    #[error("invalid module version for `{module}`: `{version}` ({message})")]
    InvalidVersion {
        module: ModuleId,
        version: String,
        message: String,
    },

    #[error("missing required module dependency: {module} -> {dependency}")]
    MissingDependency {
        module: ModuleId,
        dependency: ModuleId,
    },

    #[error("missing required seam `{seam}` for module {module}")]
    MissingSeam { module: ModuleId, seam: String },

    #[error("module dependency cycle: {chain}")]
    DependencyCycle { chain: String },

    #[error("contribution type already registered: {0}")]
    DuplicateContribution(&'static str),

    /// Slot never contributed (`take` returned `None`). Distinct from an empty batch.
    #[error("missing required contribution `{slot}` ({type_name})")]
    MissingContribution {
        slot: &'static str,
        type_name: &'static str,
    },

    #[error("module `{module}` register failed: {message}")]
    Register { module: ModuleId, message: String },

    #[error("module `{module}` initialize failed: {message}")]
    Initialize { module: ModuleId, message: String },

    #[error("module `{module}` shutdown failed: {message}")]
    Shutdown { module: ModuleId, message: String },

    #[error("registry is frozen")]
    Frozen,

    #[error(transparent)]
    Di(#[from] crate::di::DiError),

    #[error(transparent)]
    Lifecycle(#[from] crate::lifecycle::LifecycleError),

    #[error("required service missing: {0}")]
    MissingService(&'static str),

    #[error("{0}")]
    Message(String),
}

pub type ModuleResult<T> = Result<T, ModuleError>;
