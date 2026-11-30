use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Declares a managed resource — metadata only, no I/O.
#[derive(Debug, Clone)]
pub struct ResourceDefinition {
    pub id: String,
    /// Permission code required to enter this resource (list/view entry).
    pub access_permission: String,
    /// Named actions and their permission codes (default deny if absent).
    pub actions: BTreeSet<ActionDef>,
    /// Field allow-list (ADR-013): keys outside this set are stripped on project.
    pub fields: Vec<String>,
    /// Field → permission code; listed fields require the code to remain visible.
    pub field_permissions: BTreeMap<String, String>,
    /// When non-empty, only these EntryIds may access (ADR-010). Empty = any entry.
    pub allowed_entries: Vec<String>,
    /// Boolean column marking soft-deleted rows. `None` = hard delete.
    pub soft_delete_field: Option<String>,
    /// Integer column for optimistic locking. When set, updates must carry the
    /// current value (`data.<field>` or `If-Match`) and the server increments it.
    pub version_field: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ActionDef {
    pub name: String,
    pub permission: String,
}

impl ResourceDefinition {
    pub fn new(id: impl Into<String>, access_permission: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            access_permission: access_permission.into(),
            actions: BTreeSet::new(),
            fields: Vec::new(),
            field_permissions: BTreeMap::new(),
            allowed_entries: Vec::new(),
            soft_delete_field: None,
            version_field: None,
        }
    }

    /// Enable optimistic locking on an integer column (e.g. `"version"`).
    pub fn optimistic_lock(mut self, field: impl Into<String>) -> Self {
        self.version_field = Some(field.into());
        self
    }

    /// Mark deletes as soft: `delete` flips `field` to `true`, lists hide those
    /// rows, and recycle/restore/purge operate on them. Clients can never write
    /// this column directly.
    pub fn soft_delete(mut self, field: impl Into<String>) -> Self {
        self.soft_delete_field = Some(field.into());
        self
    }

    pub fn action(mut self, name: impl Into<String>, permission: impl Into<String>) -> Self {
        self.actions.insert(ActionDef {
            name: name.into(),
            permission: permission.into(),
        });
        self
    }

    /// Restrict this resource to the given product entries (ADR-010).
    pub fn entries(mut self, entries: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.allowed_entries = entries.into_iter().map(Into::into).collect();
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

    pub fn fields(mut self, fields: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.fields = fields.into_iter().map(Into::into).collect();
        self
    }

    pub fn field_permission(
        mut self,
        field: impl Into<String>,
        permission: impl Into<String>,
    ) -> Self {
        self.field_permissions
            .insert(field.into(), permission.into());
        self
    }

    pub fn action_permission(&self, action: &str) -> Option<&str> {
        self.actions
            .iter()
            .find(|a| a.name == action)
            .map(|a| a.permission.as_str())
    }

    pub fn field_permission_code(&self, field: &str) -> Option<&str> {
        self.field_permissions.get(field).map(String::as_str)
    }
}

/// Opaque record key used by providers and record checks.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RecordId(pub String);

impl RecordId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }
}

/// A row exposed by Admin (JSON for the MVP).
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub id: RecordId,
    pub data: Value,
}

/// Untrusted list request from an actor — must become [`SecuredQuery`] via Policy.
#[derive(Debug, Clone, Default)]
pub struct UserQuery {
    pub resource_id: String,
    pub limit: Option<u64>,
    pub offset: Option<u64>,
    /// Sort field name (must be in resource field allow-list when secured).
    pub sort: Option<String>,
    pub sort_desc: bool,
    /// Equality filters `field -> value` (sanitized against allow-list).
    pub filters: BTreeMap<String, String>,
    /// Substring filters `field -> value` (sanitized; compiled to LIKE).
    pub like_filters: BTreeMap<String, String>,
}

impl UserQuery {
    pub fn new(resource_id: impl Into<String>) -> Self {
        Self {
            resource_id: resource_id.into(),
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortDir {
    Asc,
    Desc,
}

/// Query that has passed Resource Access + Record Scope attachment.
#[derive(Debug, Clone)]
pub struct SecuredQuery {
    pub(crate) resource_id: String,
    pub(crate) scope: RecordScope,
    pub(crate) limit: Option<u64>,
    pub(crate) offset: Option<u64>,
    pub(crate) sort: Option<(String, SortDir)>,
    pub(crate) filters: BTreeMap<String, String>,
    pub(crate) like_filters: BTreeMap<String, String>,
}

impl SecuredQuery {
    pub fn resource_id(&self) -> &str {
        &self.resource_id
    }

    pub fn scope(&self) -> &RecordScope {
        &self.scope
    }

    pub fn limit(&self) -> Option<u64> {
        self.limit
    }

    pub fn offset(&self) -> Option<u64> {
        self.offset
    }

    pub fn sort(&self) -> Option<(&str, SortDir)> {
        self.sort.as_ref().map(|(f, d)| (f.as_str(), *d))
    }

    pub fn filters(&self) -> &BTreeMap<String, String> {
        &self.filters
    }

    pub fn like_filters(&self) -> &BTreeMap<String, String> {
        &self.like_filters
    }
}

/// Paginated list result — `total` is after scope+filters, before offset/limit.
#[derive(Debug, Clone)]
pub struct ListPage {
    pub items: Vec<Record>,
    pub total: u64,
}

/// Data-scope constraint (ADR-002 / ADR-010).
///
/// Attribute keys are **application-defined** — framework does not name tenant/store/….
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordScope {
    All,
    OwnerOnly {
        user_id: String,
    },
    /// Row JSON field `key` must equal `value`.
    AttrBound {
        key: String,
        value: String,
    },
    /// All listed attr bindings must match (AND).
    AttrsBound {
        attrs: Vec<(String, String)>,
    },
    /// Row column `key` equals any of `values` (e.g. a department subtree).
    DeptTree {
        key: String,
        values: Vec<String>,
    },
    None,
}

impl RecordScope {
    pub fn matches_record(&self, data: &serde_json::Value) -> bool {
        match self {
            Self::All => true,
            Self::None => false,
            Self::OwnerOnly { user_id } => {
                data.get("owner_id").and_then(|v| v.as_str()).unwrap_or("") == user_id
            }
            Self::AttrBound { key, value } => {
                data.get(key).and_then(|v| v.as_str()).unwrap_or("") == value
            }
            Self::AttrsBound { attrs } => attrs
                .iter()
                .all(|(k, v)| data.get(k).and_then(|x| x.as_str()).unwrap_or("") == v),
            Self::DeptTree { key, values } => {
                let actual = data.get(key).and_then(|v| v.as_str()).unwrap_or("");
                values.iter().any(|v| v == actual)
            }
        }
    }

    pub fn to_condition(&self) -> Option<forge_data::Condition> {
        match self {
            Self::All => None,
            // Always-false predicate (`1 = 0`) that references no real column.
            // Previously used a sentinel column name, which is invalid SQL if a
            // provider ever compiles it instead of short-circuiting `None`.
            Self::None => Some(forge_data::Condition::Or(Vec::new())),
            Self::OwnerOnly { user_id } => Some(forge_data::Condition::eq(
                "owner_id",
                forge_data::Value::String(user_id.clone()),
            )),
            Self::AttrBound { key, value } => Some(forge_data::Condition::eq(
                key.clone(),
                forge_data::Value::String(value.clone()),
            )),
            Self::AttrsBound { attrs } => {
                if attrs.is_empty() {
                    return None;
                }
                let parts: Vec<_> = attrs
                    .iter()
                    .map(|(k, v)| {
                        forge_data::Condition::eq(k.clone(), forge_data::Value::String(v.clone()))
                    })
                    .collect();
                Some(forge_data::Condition::And(parts))
            }
            // Empty subtree → `OR ()` (always false), same as Scope::None.
            Self::DeptTree { key, values } => Some(forge_data::Condition::Or(
                values
                    .iter()
                    .map(|v| {
                        forge_data::Condition::eq(key.clone(), forge_data::Value::String(v.clone()))
                    })
                    .collect(),
            )),
        }
    }
}
