//! Framework core primitives.
//!
//! Independent design (ADR-000). No dependency on Web / Admin / Agent.

mod authz;
mod cancel;
mod context;
mod error;
mod id;
mod principal;

pub use authz::{
    permission_pattern_covers, permission_pattern_is_valid, permissions_grant,
    AuthorizationDecision, DecisionEffect, FieldMask, Identity, NoopSessionInvalidation,
    PolicyObligation, RowConstraint, SessionInvalidation,
};
pub use cancel::Cancellation;
pub use context::{ActorKind, ModuleContext};
pub use error::{CoreError, CoreResult};
pub use id::{IdempotencyKey, ModuleId, ScopeId, TenantId, IDEMPOTENCY_KEY_MAX_LEN};
pub use principal::{AttrMap, EntryId};
