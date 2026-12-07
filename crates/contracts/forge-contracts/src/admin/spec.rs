use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use super::action::ActionSpec;
use super::field::{is_safe_field_key, FieldKind, FieldSpec, LocalizedText};
use super::relation::RelationSpec;
use super::slot::UiSlotSpec;
use super::validation::{AdminSpecError, AdminSpecResult};
use super::view::{FilterSpec, ResourceViews, SavedViewSpec};

/// Wire schema version for Admin resource specs.
pub const ADMIN_SPEC_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceIdentity {
    pub primary_key: String,
    #[serde(default)]
    pub label_field: Option<String>,
}

impl Default for ResourceIdentity {
    fn default() -> Self {
        Self {
            primary_key: "id".into(),
            label_field: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourcePermissions {
    pub access: String,
    #[serde(default)]
    pub create: Option<String>,
    #[serde(default)]
    pub update: Option<String>,
    #[serde(default)]
    pub delete: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopeSpec {
    pub key: String,
    pub permission: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceCapabilities {
    pub soft_delete: bool,
    pub optimistic_lock: bool,
    pub export: bool,
    pub import: bool,
    pub audit: bool,
    pub idempotency: bool,
}

impl Default for ResourceCapabilities {
    fn default() -> Self {
        Self {
            soft_delete: false,
            optimistic_lock: false,
            export: true,
            import: false,
            audit: false,
            idempotency: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceHookSpec {
    pub name: String,
    pub event: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationReference {
    pub owner_id: String,
    pub version: i64,
}

/// Canonical Admin resource specification (v1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdminResourceSpec {
    pub id: String,
    /// Admin HTTP prefix when it differs from the default `/admin/{id}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route_prefix: Option<String>,
    pub version: u32,
    pub owner_id: String,
    #[serde(default)]
    pub labels: Option<LocalizedText>,
    pub identity: ResourceIdentity,
    pub permissions: ResourcePermissions,
    pub fields: Vec<FieldSpec>,
    #[serde(default)]
    pub scopes: Vec<ScopeSpec>,
    #[serde(default)]
    pub views: ResourceViews,
    #[serde(default)]
    pub filters: Vec<FilterSpec>,
    #[serde(default)]
    pub relations: Vec<RelationSpec>,
    #[serde(default)]
    pub actions: Vec<ActionSpec>,
    #[serde(default)]
    pub capabilities: ResourceCapabilities,
    #[serde(default)]
    pub hooks: Vec<ResourceHookSpec>,
    #[serde(default)]
    pub migrations: Vec<MigrationReference>,
    #[serde(default)]
    pub saved_views: Vec<SavedViewSpec>,
    /// Entry allowlist (ADR-010). Empty = any entry.
    #[serde(default)]
    pub allowed_entries: Vec<String>,
    #[serde(default)]
    pub soft_delete_field: Option<String>,
    #[serde(default)]
    pub version_field: Option<String>,
    /// Additive UI slots projected onto this resource (Plan 2).
    #[serde(default)]
    pub slots: Vec<UiSlotSpec>,
}

impl AdminResourceSpec {
    pub fn new(id: impl Into<String>, access_permission: impl Into<String>) -> Self {
        let id = id.into();
        let access = access_permission.into();
        Self {
            id: id.clone(),
            route_prefix: None,
            version: ADMIN_SPEC_VERSION,
            owner_id: String::new(),
            labels: None,
            identity: ResourceIdentity::default(),
            permissions: ResourcePermissions {
                access,
                create: None,
                update: None,
                delete: None,
            },
            fields: Vec::new(),
            scopes: Vec::new(),
            views: ResourceViews::default(),
            filters: Vec::new(),
            relations: Vec::new(),
            actions: Vec::new(),
            capabilities: ResourceCapabilities::default(),
            hooks: Vec::new(),
            migrations: Vec::new(),
            saved_views: Vec::new(),
            allowed_entries: Vec::new(),
            soft_delete_field: None,
            version_field: None,
            slots: Vec::new(),
        }
    }

    pub fn slot(mut self, slot: UiSlotSpec) -> Self {
        self.slots.push(slot);
        self
    }

    pub fn entries(mut self, entries: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.allowed_entries = entries.into_iter().map(Into::into).collect();
        self
    }

    pub fn soft_delete(mut self, field: impl Into<String>) -> Self {
        self.soft_delete_field = Some(field.into());
        self.capabilities.soft_delete = true;
        self
    }

    pub fn optimistic_lock(mut self, field: impl Into<String>) -> Self {
        let key = field.into();
        // Optimistic lock versions are compared as integers.
        if let Some(existing) = self.fields.iter_mut().find(|f| f.key == key) {
            existing.kind = FieldKind::Int;
        } else {
            self.fields.push(FieldSpec::int(&key));
        }
        self.version_field = Some(key);
        self.capabilities.optimistic_lock = true;
        self
    }

    pub fn require_audit(mut self) -> Self {
        self.capabilities.audit = true;
        self
    }

    pub fn require_idempotency(mut self) -> Self {
        self.capabilities.idempotency = true;
        self
    }

    pub fn entry_allowed(&self, entry: Option<&str>) -> bool {
        if self.allowed_entries.is_empty() {
            return true;
        }
        match entry {
            Some(e) => self.allowed_entries.iter().any(|a| a == e),
            None => false,
        }
    }

    pub fn owner(mut self, owner_id: impl Into<String>) -> Self {
        self.owner_id = owner_id.into();
        self
    }

    pub fn route_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.route_prefix = Some(prefix.into());
        self
    }

    /// Effective Admin CRUD prefix used for HTTP mounting and OpenAPI metadata.
    pub fn admin_route_prefix(&self) -> String {
        self.route_prefix
            .clone()
            .unwrap_or_else(|| format!("/admin/{}", self.id))
    }

    pub fn field(mut self, field: FieldSpec) -> Self {
        self.fields.push(field);
        self
    }

    pub fn relation(mut self, relation: RelationSpec) -> Self {
        self.relations.push(relation);
        self
    }

    pub fn action(mut self, action: ActionSpec) -> Self {
        self.actions.push(action);
        self
    }

    /// Convenience: append a record action with an explicit permission code.
    pub fn named_action(mut self, name: impl Into<String>, permission: impl Into<String>) -> Self {
        self.actions
            .push(ActionSpec::record(name).permission(permission));
        self
    }

    /// Convenience: append text fields in declaration order.
    pub fn text_fields(mut self, fields: impl IntoIterator<Item = impl Into<String>>) -> Self {
        for key in fields {
            self.fields.push(FieldSpec::text(key));
        }
        self
    }

    /// Set (or create) a field's read permission code.
    pub fn field_read_permission(
        mut self,
        field: impl Into<String>,
        permission: impl Into<String>,
    ) -> Self {
        let key = field.into();
        let permission = permission.into();
        if let Some(existing) = self.fields.iter_mut().find(|f| f.key == key) {
            existing.read_permission = Some(permission);
        } else {
            self.fields
                .push(FieldSpec::text(key).read_permission(permission));
        }
        self
    }

    /// Set (or create) a field's scalar kind.
    pub fn with_field_kind(mut self, field: impl Into<String>, kind: FieldKind) -> Self {
        let key = field.into();
        if let Some(existing) = self.fields.iter_mut().find(|f| f.key == key) {
            existing.kind = kind;
        } else {
            self.fields.push(FieldSpec::new(key, kind));
        }
        self
    }

    pub fn filter(mut self, filter: FilterSpec) -> Self {
        self.filters.push(filter);
        self
    }

    pub fn scope(mut self, key: impl Into<String>, permission: impl Into<String>) -> Self {
        self.scopes.push(ScopeSpec {
            key: key.into(),
            permission: permission.into(),
        });
        self
    }

    pub fn field_map(&self) -> BTreeMap<&str, &FieldSpec> {
        self.fields.iter().map(|f| (f.key.as_str(), f)).collect()
    }

    /// Validate this resource in isolation (no cross-resource relation checks).
    pub fn validate(&self) -> AdminSpecResult<()> {
        if self.id.is_empty() {
            return Err(AdminSpecError::EmptyResourceId);
        }
        if self.permissions.access.is_empty() {
            return Err(AdminSpecError::EmptyAccessPermission);
        }
        if let Some(prefix) = &self.route_prefix {
            if !prefix.starts_with("/admin/")
                || prefix.ends_with('/')
                || prefix.chars().any(char::is_whitespace)
            {
                return Err(AdminSpecError::InvalidRoutePrefix(prefix.clone()));
            }
        }

        let mut seen_fields = BTreeSet::new();
        for field in &self.fields {
            if !is_safe_field_key(&field.key) {
                return Err(AdminSpecError::UnsafeFieldKey(field.key.clone()));
            }
            if !seen_fields.insert(field.key.clone()) {
                return Err(AdminSpecError::DuplicateField(field.key.clone()));
            }
            field.validate_definition(&field.key)?;
            if let Some(default) = &field.default {
                if default.is_null() && !field.nullable {
                    return Err(AdminSpecError::InvalidDefault(field.key.clone()));
                }
                if !default_matches_kind(default, field.kind) {
                    return Err(AdminSpecError::InvalidDefault(field.key.clone()));
                }
            }
        }

        let mut seen_actions = BTreeSet::new();
        for action in &self.actions {
            action.validate()?;
            if !seen_actions.insert(action.name.clone()) {
                return Err(AdminSpecError::DuplicateAction(action.name.clone()));
            }
        }

        let mut seen_relations = BTreeSet::new();
        for relation in &self.relations {
            if !seen_relations.insert(relation.name.clone()) {
                return Err(AdminSpecError::DuplicateRelation(relation.name.clone()));
            }
            if !is_safe_field_key(&relation.local_key) {
                return Err(AdminSpecError::UnsafeFieldKey(relation.local_key.clone()));
            }
        }

        let mut seen_filters = BTreeSet::new();
        for filter in &self.filters {
            if !seen_filters.insert(filter.key.clone()) {
                return Err(AdminSpecError::DuplicateFilter(filter.key.clone()));
            }
            if !self.fields.iter().any(|f| f.key == filter.field) {
                return Err(AdminSpecError::UnknownFilterField(
                    filter.key.clone(),
                    filter.field.clone(),
                ));
            }
        }

        for view_fields in [
            &self.views.list.fields,
            &self.views.create.fields,
            &self.views.edit.fields,
            &self.views.detail.fields,
        ] {
            for key in view_fields {
                if !self.fields.iter().any(|f| f.key == *key) {
                    return Err(AdminSpecError::UnknownViewField(key.clone()));
                }
            }
        }

        Ok(())
    }

    /// Validate including relation targets against a known resource id set.
    pub fn validate_in(&self, known_resources: &BTreeSet<String>) -> AdminSpecResult<()> {
        self.validate()?;
        for relation in &self.relations {
            if !known_resources.contains(&relation.target_resource) {
                return Err(AdminSpecError::UnknownResource(
                    relation.target_resource.clone(),
                ));
            }
        }
        Ok(())
    }
}

fn default_matches_kind(value: &serde_json::Value, kind: FieldKind) -> bool {
    use serde_json::Value;
    match (kind, value) {
        (_, Value::Null) => true,
        (
            FieldKind::Text | FieldKind::Uuid | FieldKind::Enum | FieldKind::Date,
            Value::String(_),
        ) => true,
        (FieldKind::Timestamp, Value::String(_) | Value::Number(_)) => true,
        (FieldKind::Int, Value::Number(n)) => n.is_i64() || n.is_u64(),
        (FieldKind::Float | FieldKind::Decimal, Value::Number(_)) => true,
        (FieldKind::Bool, Value::Bool(_)) => true,
        (FieldKind::Json, _) => true,
        _ => false,
    }
}
