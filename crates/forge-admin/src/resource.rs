use serde_json::Value;
use std::collections::BTreeSet;

/// Declares a managed resource — metadata only, no I/O.
#[derive(Debug, Clone)]
pub struct ResourceDefinition {
    pub id: String,
    /// Permission code required to enter this resource (list/view entry).
    pub access_permission: String,
    /// Named actions and their permission codes (default deny if absent).
    pub actions: BTreeSet<ActionDef>,
    /// Field allow-list for future Field Authz; unused in MVP list/view.
    pub fields: Vec<String>,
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
        }
    }

    pub fn action(mut self, name: impl Into<String>, permission: impl Into<String>) -> Self {
        self.actions.insert(ActionDef {
            name: name.into(),
            permission: permission.into(),
        });
        self
    }

    pub fn fields(mut self, fields: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.fields = fields.into_iter().map(Into::into).collect();
        self
    }

    pub fn action_permission(&self, action: &str) -> Option<&str> {
        self.actions
            .iter()
            .find(|a| a.name == action)
            .map(|a| a.permission.as_str())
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
#[derive(Debug, Clone)]
pub struct UserQuery {
    pub resource_id: String,
    pub limit: Option<u64>,
}

/// Query that has passed Resource Access + Record Scope attachment.
#[derive(Debug, Clone)]
pub struct SecuredQuery {
    pub(crate) resource_id: String,
    pub(crate) scope: RecordScope,
    pub(crate) limit: Option<u64>,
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
}

/// Data-scope constraint (ADR-002 / ADR-010).
///
/// Attribute keys are **application-defined** — framework does not name tenant/store/….
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordScope {
    All,
    OwnerOnly { user_id: String },
    /// Row JSON field `key` must equal `value`.
    AttrBound { key: String, value: String },
    /// All listed attr bindings must match (AND).
    AttrsBound { attrs: Vec<(String, String)> },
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
            Self::AttrsBound { attrs } => attrs.iter().all(|(k, v)| {
                data.get(k).and_then(|x| x.as_str()).unwrap_or("") == v
            }),
        }
    }

    pub fn to_condition(&self) -> Option<forge_data::Condition> {
        match self {
            Self::All => None,
            Self::None => Some(forge_data::Condition::eq(
                "__impossible__",
                forge_data::Value::Null,
            )),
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
        }
    }
}
