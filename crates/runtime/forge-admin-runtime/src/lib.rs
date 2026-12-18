//! Admin capability (ADR-002 / ADR-008). Optional — Kernel does not depend on this crate.
//!
//! Four authorization dimensions have **separate** APIs:
//! - Resource Access → [`AdminPolicy::can_access_resource`]
//! - Action → [`AdminPolicy::can_action`]
//! - Record → [`AdminPolicy::authorize_record`]
//! - Data Scope → [`AdminPolicy::record_scope`] → attached on [`SecuredQuery`]

mod action;
pub mod approvals;
pub mod usage;
mod audit;
mod contribution;
mod error;
pub mod feature_gate;
pub mod field_validation;
mod field_value;
mod admin_route_scope;
mod menu_surface;
mod menu_seed;
mod meta;
mod shell_pack;
mod outbox;
mod policy;
mod projection;
mod provider;
mod query_params;
mod relation;
mod resource;
mod saved_view;
mod schema_export;
mod sql;
mod tools;
mod uow;
mod validation;

#[cfg(feature = "postgres")]
mod pg_audit;

#[cfg(feature = "auth-web")]
mod action_http;
#[cfg(feature = "auth-web")]
mod http;
#[cfg(feature = "auth-web")]
mod meta_http;
#[cfg(feature = "auth-web")]
mod relation_http;
#[cfg(feature = "auth-web")]
mod saved_view_http;

mod xlsx;

pub use contribution::{
    AdminResourceContribution, MenuContribution, MigrationContribution, MigrationFragment,
    PermissionContribution, ResourceProviderContribution, UiSlotContribution,
};
pub use projection::{
    project_admin, AdminProjection, AdminProjectionContribution, ProjectAdminOutput,
    ProjectionError, ProjectionErrorCode,
};
pub use xlsx::{export_bytes, import_rows};

pub use action::{visible_actions, ActionContext, ActionFuture, ActionHandler, ActionOutcome};
pub use audit::{
    audit_scope_from_context, AuditDataScope, AuditEntry, AuditFilter, AuditFuture, AuditSink,
    MemoryAuditLog,
};
pub use error::{AdminError, AdminResult};
pub use feature_gate::{FeatureGate, SharedFeatureGate};
pub use field_validation::CompiledFieldValidator;
pub use field_value::FieldValueParser;
/// Canonical Admin specification DTOs (`forge-contracts::admin`).
pub use forge_contracts::admin::{
    ActionKind as AdminActionKind, ActionSpec as AdminActionSpec, AdminResourceSpec,
    AdminSpecError, AdminSpecResult, FieldSpec as AdminFieldSpec, FieldVisibility,
    RelationSpec as AdminRelationSpec, UiSlotSpec, ViewKind, ADMIN_SPEC_VERSION,
};
pub use forge_kernel::core::{
    AuthorizationDecision, DecisionEffect, FieldMask, PolicyObligation, RowConstraint,
};
#[cfg(feature = "web")]
pub use menu_seed::append_audit;
pub use admin_route_scope::{AdminRouteScope, AdminRouteScopeContribution};
pub use menu_seed::{button_seed, i18n_map, ApplicationSurface, MenuSeed, SharedAudit};
pub use menu_surface::MenuSurface;
pub use shell_pack::{
    ApplicationSurfaceContribution, ShellIncludes, ShellPack, ShellPackContribution,
};
pub use meta::{
    AdminMeta, AdminMetaAction, AdminMetaDocument, AdminMetaField, AdminMetaFilter,
    AdminMetaRelation, AdminMetaResource, AdminMetaViews,
};
pub use outbox::RecordingOutbox;
#[cfg(feature = "postgres")]
pub use pg_audit::{PgAuditLog, SCHEMA_SQL as PG_AUDIT_SCHEMA_SQL};
pub use policy::{
    authorize_action, authorize_list_scope, authorize_view, authorize_writable_fields,
    decide_action, filter_find, merge_record_data, project_list, secure_query,
    secure_unsecured_query, AdminPolicy, AdminPrincipal, PermissionPolicy,
};
pub use provider::{
    notes_resource, AdminProviderFuture, AdminRuntime, MemoryJsonStore, MemoryKvProvider,
    MemoryNotesStore, ResourceDataProvider, BATCH_LIMIT,
};
pub use query_params::{
    parse_list_query, parse_page_request, reject_unsupported_list_aliases, PageRequest,
    QueryParseError,
    UnsecuredQueryRequest, PAGE_PARAM, PAGE_SIZE_PARAM,
};
pub use relation::{belongs_to_labeled, has_many_writable, RelationDataProvider, RelationLoadPlan};
pub use resource::{
    FieldKind, ListPage, Record, RecordId, RecordScope, SecuredQuery, SortDir, UserQuery,
    MAX_LIST_PAGE_SIZE,
};
pub use saved_view::{
    project_saved_view, validate_saved_view_query, MemorySavedViewStore, SavedView,
    SavedViewCreate, SavedViewFuture, SavedViewPatch, SavedViewStore, SavedViewVisibility,
    SAVED_VIEW_SHARE_PERMISSION,
};
pub use schema_export::{
    admin_schema_json, admin_schema_json_for_sku, admin_schema_json_with_slots,
    build_admin_schema, build_admin_schema_for_sku, build_admin_schema_with_slots,
    export_admin_schema, export_admin_schema_for_sku, export_admin_schema_with_slots,
    AdminSchemaArtifact,
};
pub use sql::{ColumnType, TableResourceProvider};
pub use tools::{mcp_admin_tools, McpListQueryArgs, McpSortArg, McpToolSpec, MCP_ADMIN_TOOL_NAMES};
pub use uow::{memory_unit_of_work, AdminUnitFuture, AdminUnitOfWork, MemoryAdminUnitOfWork};
pub use validation::{
    export_fields, import_fields, project_for_view, validate_create, validate_create_record,
    validate_filter, validate_search_field, validate_sort_field, validate_update,
    validate_update_record,
};

#[cfg(feature = "auth-web")]
pub use action_http::mount_resource_actions;
#[cfg(feature = "auth-web")]
pub use http::{
    mount_access_check, mount_admin_meta, mount_audit_log, mount_resource_crud, mount_saved_views,
    SharedAdmin,
};
#[cfg(feature = "auth-web")]
pub use saved_view_http::{SavedViewsState, SharedSavedViews};
