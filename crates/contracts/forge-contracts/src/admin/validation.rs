use thiserror::Error;

pub type AdminSpecResult<T> = Result<T, AdminSpecError>;

/// Stable machine code for Admin / Web field validation failures.
pub const VALIDATION_FAILED_CODE: &str = "validation_failed";

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AdminSpecError {
    #[error("duplicate field key: {0}")]
    DuplicateField(String),
    #[error("unsafe field key: {0}")]
    UnsafeFieldKey(String),
    #[error("unknown relation target resource: {0}")]
    UnknownResource(String),
    #[error("action `{0}` is missing a permission")]
    MissingActionPermission(String),
    #[error("invalid action name: {0}")]
    InvalidActionName(String),
    #[error("action `{0}` has an invalid selection rule")]
    InvalidActionSelection(String),
    #[error("duplicate action name: {0}")]
    DuplicateAction(String),
    #[error("duplicate relation name: {0}")]
    DuplicateRelation(String),
    #[error("duplicate filter key: {0}")]
    DuplicateFilter(String),
    #[error("filter `{0}` references unknown field `{1}`")]
    UnknownFilterField(String, String),
    #[error("view references unknown field: {0}")]
    UnknownViewField(String),
    #[error("invalid default for field: {0}")]
    InvalidDefault(String),
    #[error("invalid length range for field: {0}")]
    InvalidLengthRange(String),
    #[error("invalid numeric range for field: {0}")]
    InvalidNumericRange(String),
    #[error("invalid pattern for field: {0}")]
    InvalidPattern(String),
    #[error("enum values required for field: {0}")]
    EnumValuesRequired(String),
    #[error("validation constraint kind mismatch for field: {0}")]
    ValidationKindMismatch(String),
    #[error("resource id is empty")]
    EmptyResourceId,
    #[error("access permission is empty")]
    EmptyAccessPermission,
    #[error("invalid Admin route prefix: {0}")]
    InvalidRoutePrefix(String),
    #[error("schema export io: {0}")]
    Io(String),
}
