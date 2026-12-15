use thiserror::Error;

pub type ComposeResult<T> = Result<T, ComposeError>;

#[derive(Debug, Error)]
pub enum ComposeError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("toml: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("duplicate module row id after resolve: {0}")]
    DuplicateId(String),
    #[error("unknown module id in catalog: {0}")]
    UnknownModule(String),
    #[error("missing required seam {seam} (required by module {module})")]
    MissingSeam { module: String, seam: String },
    #[error("duplicate seam provider {seam}: {left} and {right}")]
    DuplicateSeam {
        seam: String,
        left: String,
        right: String,
    },
    #[error("missing required dependency {dependency} (required by module {module})")]
    MissingDependency { module: String, dependency: String },
    #[error("disabled dependency {dependency} (required by module {module})")]
    DisabledDependency { module: String, dependency: String },
    #[error("contract mismatch for {module}: requires {dependency} {required}, found {found}")]
    ContractMismatch {
        module: String,
        dependency: String,
        required: String,
        found: String,
    },
    #[error("hosted module `{module}` has no enabled host (declared hosts: {hosts})")]
    HostedHostMissing { module: String, hosts: String },
    #[error("hosted host chain broken for `{module}`: {chain}")]
    HostedChainBroken { module: String, chain: String },
    #[error("{0}")]
    Message(String),
}
