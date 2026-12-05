//! Contribution-carried Capability contract metadata (ADR-022).
//!
//! Capability is subordinate to ADR-021 vocabulary; it is not a top-level
//! assembly noun and does not revive `crates/capabilities/`.

mod binding;
mod contribution;
mod descriptor;
mod error;
mod policy;

pub use binding::{
    CapabilityBinding, CapabilityInvokeContext, CapabilityInvoker, ModuleContextBridge,
};
pub use contribution::{CapabilityContribution, OwnedCapabilityBinding};
pub use descriptor::{
    AuditClass, CapabilityDescriptor, CapabilityDescriptorBuilder, CapabilityKind, EffectClass,
    IdempotencyClass, SchemaRef, CAPABILITY_DESCRIPTOR_FORMAT,
};
pub use error::{CapabilityError, CapabilityErrorCode, CapabilityResult};
pub use policy::CapabilityPolicy;
