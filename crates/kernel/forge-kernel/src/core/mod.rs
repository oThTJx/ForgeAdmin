//! Framework core primitives.
//!
//! Independent design (ADR-000). No dependency on Web / Admin / Agent.

mod authz;
mod cancel;
mod error;
mod id;
mod principal;

pub use authz::{
    permissions_grant, AuthorizationDecision, DecisionEffect, FieldMask, Identity,
    NoopSessionInvalidation, PolicyObligation, RowConstraint, SessionInvalidation,
};
pub use cancel::Cancellation;
pub use error::{CoreError, CoreResult};
pub use id::{ModuleId, ScopeId};
pub use principal::{AttrMap, EntryId};
