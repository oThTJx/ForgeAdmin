use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Scalar / structured field kinds for Admin specs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    Text,
    Int,
    Float,
    Bool,
    Timestamp,
    Date,
    Json,
    Uuid,
    Decimal,
    Enum,
}

/// Where a field may appear.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldVisibility {
    Hidden,
    ReadOnly,
    ReadWrite,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalizedText {
    pub default: String,
    #[serde(default)]
    pub i18n: BTreeMap<String, String>,
}

impl LocalizedText {
    pub fn new(default: impl Into<String>) -> Self {
        Self {
            default: default.into(),
            i18n: BTreeMap::new(),
        }
    }
}

/// Per-field validation constraints.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FieldValidation {
    pub min_length: Option<u64>,
    pub max_length: Option<u64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub pattern: Option<String>,
    pub enum_values: Vec<String>,
}

/// Canonical field specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldSpec {
    pub key: String,
    pub kind: FieldKind,
    pub nullable: bool,
    #[serde(default)]
    pub default: Option<serde_json::Value>,
    #[serde(default)]
    pub validation: FieldValidation,
    pub list: FieldVisibility,
    pub form: FieldVisibility,
    pub detail: FieldVisibility,
    pub filterable: bool,
    pub sortable: bool,
    pub searchable: bool,
    pub exportable: bool,
    pub importable: bool,
    #[serde(default)]
    pub read_permission: Option<String>,
    #[serde(default)]
    pub write_permission: Option<String>,
    #[serde(default)]
    pub filter_operators: Vec<String>,
    #[serde(default)]
    pub editor: Option<String>,
    #[serde(default)]
    pub labels: Option<LocalizedText>,
}

impl FieldSpec {
    pub fn text(key: impl Into<String>) -> Self {
        Self::new(key, FieldKind::Text)
    }

    pub fn int(key: impl Into<String>) -> Self {
        Self::new(key, FieldKind::Int)
    }

    pub fn bool(key: impl Into<String>) -> Self {
        Self::new(key, FieldKind::Bool)
    }

    pub fn json(key: impl Into<String>) -> Self {
        Self::new(key, FieldKind::Json)
    }

    pub fn timestamp(key: impl Into<String>) -> Self {
        Self::new(key, FieldKind::Timestamp)
    }

    pub fn new(key: impl Into<String>, kind: FieldKind) -> Self {
        Self {
            key: key.into(),
            kind,
            nullable: true,
            default: None,
            validation: FieldValidation::default(),
            list: FieldVisibility::ReadWrite,
            form: FieldVisibility::ReadWrite,
            detail: FieldVisibility::ReadWrite,
            filterable: true,
            sortable: true,
            searchable: false,
            exportable: true,
            importable: true,
            read_permission: None,
            write_permission: None,
            filter_operators: Vec::new(),
            editor: None,
            labels: None,
        }
    }

    pub fn required(mut self) -> Self {
        self.nullable = false;
        self
    }

    pub fn hidden(mut self) -> Self {
        self.list = FieldVisibility::Hidden;
        self.form = FieldVisibility::Hidden;
        self.detail = FieldVisibility::Hidden;
        self.filterable = false;
        self.sortable = false;
        self.searchable = false;
        self.exportable = false;
        self.importable = false;
        self
    }

    /// Writable on create/edit forms but hidden from list/export/detail.
    pub fn form_only(mut self) -> Self {
        self.list = FieldVisibility::Hidden;
        self.form = FieldVisibility::ReadWrite;
        self.detail = FieldVisibility::Hidden;
        self.filterable = false;
        self.sortable = false;
        self.searchable = false;
        self.exportable = false;
        self.importable = true;
        self
    }

    pub fn read_only(mut self) -> Self {
        self.list = FieldVisibility::ReadOnly;
        self.form = FieldVisibility::ReadOnly;
        self.detail = FieldVisibility::ReadOnly;
        self
    }

    pub fn read_permission(mut self, code: impl Into<String>) -> Self {
        self.read_permission = Some(code.into());
        self
    }

    pub fn write_permission(mut self, code: impl Into<String>) -> Self {
        self.write_permission = Some(code.into());
        self
    }

    pub fn with_validation(mut self, validation: FieldValidation) -> Self {
        self.validation = validation;
        self
    }

    /// Reject inconsistent constraint declarations before registration.
    pub fn validate_definition(&self, field: &str) -> super::validation::AdminSpecResult<()> {
        use super::validation::AdminSpecError;
        use FieldKind::*;

        let v = &self.validation;
        if let (Some(min), Some(max)) = (v.min_length, v.max_length) {
            if min > max {
                return Err(AdminSpecError::InvalidLengthRange(field.into()));
            }
        }
        if let (Some(min), Some(max)) = (v.min, v.max) {
            if min > max {
                return Err(AdminSpecError::InvalidNumericRange(field.into()));
            }
        }

        let length_ok = matches!(self.kind, Text);
        let numeric_ok = matches!(self.kind, Int | Float | Decimal);
        let pattern_ok = matches!(self.kind, Text);
        let enum_ok = matches!(self.kind, Enum);

        if (v.min_length.is_some() || v.max_length.is_some()) && !length_ok {
            return Err(AdminSpecError::ValidationKindMismatch(field.into()));
        }
        if (v.min.is_some() || v.max.is_some()) && !numeric_ok {
            return Err(AdminSpecError::ValidationKindMismatch(field.into()));
        }
        if v.pattern.is_some() && !pattern_ok {
            return Err(AdminSpecError::ValidationKindMismatch(field.into()));
        }
        if !v.enum_values.is_empty() && !enum_ok {
            return Err(AdminSpecError::ValidationKindMismatch(field.into()));
        }

        if matches!(self.kind, Enum) && v.enum_values.is_empty() {
            return Err(AdminSpecError::EnumValuesRequired(field.into()));
        }

        if let Some(pattern) = &v.pattern {
            if regex::Regex::new(pattern).is_err() {
                return Err(AdminSpecError::InvalidPattern(field.into()));
            }
        }

        Ok(())
    }
}

/// Returns true when `key` is a safe identifier (snake_case / alphanumeric).
pub fn is_safe_field_key(key: &str) -> bool {
    if key.is_empty() || key.len() > 64 {
        return false;
    }
    let mut chars = key.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}
