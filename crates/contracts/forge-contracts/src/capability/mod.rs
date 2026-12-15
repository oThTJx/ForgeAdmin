//! Contribution-carried Capability contract metadata (ADR-022).
//!
//! Capability is subordinate to ADR-021 vocabulary; it is not a top-level
//! assembly noun and does not revive `crates/capabilities/`.

mod binding;
mod contribution;
mod descriptor;
mod error;
mod policy;
mod schema;
mod tenant;

pub use binding::{
    CapabilityBinding, CapabilityInvokeContext, CapabilityInvoker, ModuleContextBridge,
};
pub use contribution::{CapabilityContribution, OwnedCapabilityBinding};
pub use descriptor::{
    AuditClass, CapabilityDescriptor, CapabilityDescriptorBuilder, CapabilityKind, EffectClass,
    IdempotencyClass, CAPABILITY_DESCRIPTOR_FORMAT,
};
pub use error::{CapabilityError, CapabilityErrorCode, CapabilityResult};
pub use policy::CapabilityPolicy;
pub use schema::SchemaRef;
pub use tenant::{read_tenant_scope_from_identity, TenantMode, TenantScope};
