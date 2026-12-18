//! Framework core primitives.
//!
//! Independent design (ADR-000). No dependency on Web / Admin / Agent.

mod authz;
mod cancel;
mod context;
mod error;
mod id;
mod principal;
mod tenant_attr;
mod tenant_context;

pub use authz::{
    permission_pattern_covers, permission_pattern_is_valid, permissions_grant,
    AuthorizationDecision, DecisionEffect, FieldMask, Identity, NoopSessionInvalidation,
    PolicyObligation, RowConstraint, SessionInvalidation,
};
pub use cancel::Cancellation;
pub use context::{ActorKind, ModuleContext};
pub use error::{CoreError, CoreResult};
pub use id::{
    is_valid_tenant_id, validate_tenant_id, IdempotencyKey, ModuleId, ScopeId, TenantId,
    IDEMPOTENCY_KEY_MAX_LEN, TENANT_ID_MAX_LEN,
};
pub use principal::{AttrMap, EntryId};
pub use tenant_attr::{
    attrs_tenant, attrs_tenant_context, attrs_tenant_product, identity_tenant,
    identity_tenant_context, SINGLE_TENANT_ID, TENANT_ATTR, TENANT_CONTEXT_ATTR, TENANT_ID_FIELD,
    TENANT_PRODUCT_ATTR,
};
pub use tenant_context::{
    current_tenant, current_tenant_id, current_tenant_product, current_tenant_product_id,
    require_tenant_product_id, with_tenant, with_tenant_product, TenantContext, TenantProductScope,
};
