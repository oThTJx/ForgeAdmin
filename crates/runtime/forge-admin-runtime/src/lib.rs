//! Admin capability (ADR-002 / ADR-008). Optional — Kernel does not depend on this crate.
//!
//! Four authorization dimensions have **separate** APIs:
//! - Resource Access → [`AdminPolicy::can_access_resource`]
//! - Action → [`AdminPolicy::can_action`]
//! - Record → [`AdminPolicy::authorize_record`]
//! - Data Scope → [`AdminPolicy::record_scope`] → attached on [`SecuredQuery`]

mod audit;
mod error;
mod field_value;
mod outbox;
mod policy;
mod provider;
mod query_params;
mod resource;
mod sql;

#[cfg(feature = "postgres")]
mod pg_audit;

#[cfg(feature = "auth-web")]
mod http;

mod xlsx;

pub use xlsx::{export_bytes, import_rows};

pub use audit::{AuditEntry, AuditFuture, AuditSink, MemoryAuditLog};
pub use error::{AdminError, AdminResult};
pub use field_value::FieldValueParser;
pub use outbox::RecordingOutbox;
#[cfg(feature = "postgres")]
pub use pg_audit::{PgAuditLog, SCHEMA_SQL as PG_AUDIT_SCHEMA_SQL};
pub use policy::{
    authorize_action, authorize_list_scope, authorize_view, authorize_writable_fields, decide_action,
    filter_find, merge_record_data, project_list, secure_query, secure_unsecured_query, AdminPolicy,
    AdminPrincipal, PermissionPolicy,
};
pub use forge_kernel::core::{
    AuthorizationDecision, DecisionEffect, FieldMask, PolicyObligation, RowConstraint,
};
pub use provider::{
    notes_resource, AdminProviderFuture, AdminRuntime, MemoryJsonStore, MemoryKvProvider,
    MemoryNotesStore, ResourceDataProvider, BATCH_LIMIT,
};
pub use query_params::{parse_refine_query, QueryParseError, UnsecuredQueryRequest};
pub use resource::{
    ActionDef, FieldKind, ListPage, Record, RecordId, RecordScope, ResourceDefinition,
    SecuredQuery, SortDir, UserQuery,
};
pub use sql::{ColumnType, TableResourceProvider};

#[cfg(feature = "auth-web")]
pub use http::{mount_access_check, mount_audit_log, mount_resource_crud};
