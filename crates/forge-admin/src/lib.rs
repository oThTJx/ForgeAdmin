//! Admin capability (ADR-002 / ADR-008). Optional — Kernel does not depend on this crate.
//!
//! Four authorization dimensions have **separate** APIs:
//! - Resource Access → [`AdminPolicy::can_access_resource`]
//! - Action → [`AdminPolicy::can_action`]
//! - Record → [`AdminPolicy::authorize_record`]
//! - Data Scope → [`AdminPolicy::record_scope`] → attached on [`SecuredQuery`]

mod contribution;
mod error;
mod policy;
mod provider;
mod resource;

pub use contribution::AdminContribution;
pub use error::{AdminError, AdminResult};
pub use policy::{
    authorize_action, authorize_view, filter_find, secure_query, AdminPolicy, AdminPrincipal,
    PermissionPolicy,
};
pub use provider::{notes_resource, AdminRuntime, MemoryNotesStore, ResourceDataProvider};
pub use resource::{
    ActionDef, Record, RecordId, RecordScope, ResourceDefinition, SecuredQuery, UserQuery,
};
