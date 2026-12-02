use serde::{Deserialize, Serialize};

use super::field::LocalizedText;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RelationKind {
    BelongsTo,
    HasOne,
    HasMany,
    ManyToMany,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelationSpec {
    pub name: String,
    pub kind: RelationKind,
    pub local_key: String,
    pub target_resource: String,
    pub remote_key: String,
    #[serde(default)]
    pub label_field: Option<String>,
    #[serde(default)]
    pub search_fields: Vec<String>,
    pub readable: bool,
    pub writable: bool,
    pub nested_crud: bool,
    #[serde(default)]
    pub labels: Option<LocalizedText>,
}

impl RelationSpec {
    pub fn belongs_to(
        local_key: impl Into<String>,
        target_resource: impl Into<String>,
        remote_key: impl Into<String>,
    ) -> Self {
        let local_key = local_key.into();
        Self {
            name: local_key.clone(),
            kind: RelationKind::BelongsTo,
            local_key,
            target_resource: target_resource.into(),
            remote_key: remote_key.into(),
            label_field: None,
            search_fields: Vec::new(),
            readable: true,
            writable: false,
            nested_crud: false,
            labels: None,
        }
    }

    pub fn has_many(
        name: impl Into<String>,
        local_key: impl Into<String>,
        target_resource: impl Into<String>,
        remote_key: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            kind: RelationKind::HasMany,
            local_key: local_key.into(),
            target_resource: target_resource.into(),
            remote_key: remote_key.into(),
            label_field: None,
            search_fields: Vec::new(),
            readable: true,
            writable: false,
            nested_crud: false,
            labels: None,
        }
    }
}
