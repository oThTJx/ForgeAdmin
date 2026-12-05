//! Admin specification and schema contracts.

mod action;
mod field;
mod relation;
mod slot;
mod spec;
mod validation;
mod view;

pub use action::{ActionKind, ActionSelection, ActionSpec};
pub use field::{
    is_safe_field_key, FieldKind, FieldSpec, FieldValidation, FieldVisibility, LocalizedText,
};
pub use relation::{RelationKind, RelationSpec};
pub use slot::UiSlotSpec;
pub use spec::{
    AdminResourceSpec, MigrationReference, ResourceCapabilities, ResourceHookSpec,
    ResourceIdentity, ResourcePermissions, ScopeSpec, ADMIN_SPEC_VERSION,
};
pub use validation::{AdminSpecError, AdminSpecResult, VALIDATION_FAILED_CODE};
pub use view::{FilterSpec, ResourceViews, SavedViewSpec, ViewKind, ViewSpec};
