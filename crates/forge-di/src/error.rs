use crate::key::ServiceKey;
use crate::lifetime::ServiceLifetime;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DiError {
    #[error("service already registered: {0}")]
    DuplicateRegistration(ServiceKey),

    #[error("service not registered: {0}")]
    NotRegistered(ServiceKey),

    #[error("container is frozen; registration is closed")]
    Frozen,

    #[error("container is shut down; resolution rejected")]
    ShutDown,

    #[error("scoped service {0} requires an active scope")]
    ScopeRequired(ServiceKey),

    #[error("scope is closed")]
    ScopeClosed,

    #[error("circular dependency: {chain}")]
    CircularDependency { chain: String },

    #[error(
        "lifetime violation: {consumer} ({consumer_lt:?}) depends on {dependency} ({dependency_lt:?})"
    )]
    LifetimeViolation {
        consumer: ServiceKey,
        consumer_lt: ServiceLifetime,
        dependency: ServiceKey,
        dependency_lt: ServiceLifetime,
    },

    #[error("missing dependency: {consumer} → {dependency}")]
    MissingDependency {
        consumer: ServiceKey,
        dependency: ServiceKey,
    },

    #[error("factory failed for {service}: {message}")]
    Factory {
        service: ServiceKey,
        message: String,
    },

    #[error("type restore failed for {0}")]
    TypeRestore(ServiceKey),
}

pub type DiResult<T> = Result<T, DiError>;
