use serde::{Deserialize, Serialize};

use super::field::LocalizedText;

/// Built-in generated Admin views.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewKind {
    List,
    Create,
    Edit,
    Detail,
    Export,
    Import,
}

/// One generated or custom view binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewSpec {
    pub kind: ViewKind,
    pub enabled: bool,
    #[serde(default)]
    pub component_key: Option<String>,
    #[serde(default)]
    pub fields: Vec<String>,
    #[serde(default)]
    pub labels: Option<LocalizedText>,
}

impl ViewSpec {
    pub fn generated(kind: ViewKind) -> Self {
        Self {
            kind,
            enabled: true,
            component_key: None,
            fields: Vec::new(),
            labels: None,
        }
    }

    pub fn disabled(kind: ViewKind) -> Self {
        Self {
            kind,
            enabled: false,
            component_key: None,
            fields: Vec::new(),
            labels: None,
        }
    }
}

/// Default quartet of resource views.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceViews {
    pub list: ViewSpec,
    pub create: ViewSpec,
    pub edit: ViewSpec,
    pub detail: ViewSpec,
}

impl Default for ResourceViews {
    fn default() -> Self {
        Self {
            list: ViewSpec::generated(ViewKind::List),
            create: ViewSpec::generated(ViewKind::Create),
            edit: ViewSpec::generated(ViewKind::Edit),
            detail: ViewSpec::generated(ViewKind::Detail),
        }
    }
}

/// User-saved list view (columns / filters / sort).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedViewSpec {
    pub id: String,
    pub name: String,
    pub owner_user_id: Option<String>,
    pub shared: bool,
    #[serde(default)]
    pub columns: Vec<String>,
    #[serde(default)]
    pub filters: serde_json::Value,
    #[serde(default)]
    pub sort: Vec<String>,
}

/// Declared filter facet on a resource.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterSpec {
    pub key: String,
    pub field: String,
    #[serde(default)]
    pub operators: Vec<String>,
    #[serde(default)]
    pub labels: Option<LocalizedText>,
}

impl FilterSpec {
    pub fn on_field(key: impl Into<String>, field: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            field: field.into(),
            operators: Vec::new(),
            labels: None,
        }
    }
}
