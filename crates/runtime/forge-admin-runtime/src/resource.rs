use forge_contracts::admin::{AdminResourceSpec, FieldKind as AdminFieldKind};
use forge_data::{
    FilterExpr, FilterOperator, Pagination, QueryPlan, SortDirection, Value as DataValue,
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Declared scalar kind used when coercing query filter values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Text,
    Int,
    Float,
    Bool,
    Timestamp,
    Date,
    Json,
}

/// Internal execution view derived from [`AdminResourceSpec`] (not a public API).
#[derive(Debug, Clone)]
pub(crate) struct ExecutionResource {
    /// Canonical Admin resource id (used for tenant allowlist matching).
    pub id: String,
    /// Permission code required to enter this resource (list/view entry).
    pub access_permission: String,
    /// Named actions and their permission codes (default deny if absent).
    pub actions: BTreeSet<ActionDef>,
    /// Field allow-list (ADR-013): keys outside this set are stripped on project.
    pub fields: Vec<String>,
    /// Field → permission code; listed fields require the code to remain visible.
    pub field_permissions: BTreeMap<String, String>,
    /// Optional field kinds for typed filter coercion (default [`FieldKind::Text`]).
    pub field_types: BTreeMap<String, FieldKind>,
    /// When non-empty, only these EntryIds may access (ADR-010). Empty = any entry.
    pub allowed_entries: Vec<String>,
    /// Boolean column marking soft-deleted rows. `None` = hard delete.
    pub soft_delete_field: Option<String>,
    /// Integer column for optimistic locking. When set, updates must carry the
    /// current value (`data.<field>` or `If-Match`) and the server increments it.
    pub version_field: Option<String>,
    /// When true, successful write authorizations include `RequireAudit`.
    pub require_audit: bool,
    /// When true, successful write authorizations include `RequireIdempotency`.
    pub require_idempotency: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ActionDef {
    pub name: String,
    pub permission: String,
}

impl ExecutionResource {
    pub fn new(access_permission: impl Into<String>) -> Self {
        Self {
            id: String::new(),
            access_permission: access_permission.into(),
            actions: BTreeSet::new(),
            fields: Vec::new(),
            field_permissions: BTreeMap::new(),
            field_types: BTreeMap::new(),
            allowed_entries: Vec::new(),
            soft_delete_field: None,
            version_field: None,
            require_audit: false,
            require_idempotency: false,
        }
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

    pub fn action_permission(&self, action: &str) -> Option<&str> {
        self.actions
            .iter()
            .find(|a| a.name == action)
            .map(|a| a.permission.as_str())
    }

    pub fn field_permission_code(&self, field: &str) -> Option<&str> {
        self.field_permissions.get(field).map(String::as_str)
    }

    pub fn field_kind(&self, field: &str) -> FieldKind {
        self.field_types
            .get(field)
            .copied()
            .unwrap_or(FieldKind::Text)
    }

    /// Derive the execution view from a canonical Admin spec.
    pub fn from_admin_spec(spec: &AdminResourceSpec) -> Self {
        let mut def = Self::new(spec.permissions.access.clone());
        def.id = spec.id.clone();
        def.allowed_entries = spec.allowed_entries.clone();
        def.soft_delete_field = spec.soft_delete_field.clone();
        def.version_field = spec.version_field.clone();
        def.require_audit = spec.capabilities.audit;
        def.require_idempotency = spec.capabilities.idempotency;
        def.fields = spec.fields.iter().map(|f| f.key.clone()).collect();
        for field in &spec.fields {
            def.field_types
                .insert(field.key.clone(), unmap_field_kind(field.kind));
            if let Some(perm) = &field.read_permission {
                def.field_permissions
                    .insert(field.key.clone(), perm.clone());
            }
        }
        if let Some(soft) = &spec.soft_delete_field {
            def.field_types.insert(soft.clone(), FieldKind::Bool);
        }
        if let Some(version) = &spec.version_field {
            def.field_types.insert(version.clone(), FieldKind::Int);
        }
        for action in &spec.actions {
            if let Some(permission) = &action.permission {
                def.actions.insert(ActionDef {
                    name: action.name.clone(),
                    permission: permission.clone(),
                });
            }
        }
        def
    }
}

fn unmap_field_kind(kind: AdminFieldKind) -> FieldKind {
    match kind {
        AdminFieldKind::Text
        | AdminFieldKind::Uuid
        | AdminFieldKind::Enum
        | AdminFieldKind::Decimal => FieldKind::Text,
        AdminFieldKind::Int => FieldKind::Int,
        AdminFieldKind::Float => FieldKind::Float,
        AdminFieldKind::Bool => FieldKind::Bool,
        AdminFieldKind::Timestamp => FieldKind::Timestamp,
        AdminFieldKind::Date => FieldKind::Date,
        AdminFieldKind::Json => FieldKind::Json,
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
    /// Cross-field keyword search (`q`).
    pub search: Option<String>,
}

impl UserQuery {
    pub fn new(resource_id: impl Into<String>) -> Self {
        Self {
            resource_id: resource_id.into(),
            ..Default::default()
        }
    }

    /// Build from MCP / HTTP-style page coordinates (`page` is 1-based).
    pub fn with_page(mut self, page: u64, page_size: u64) -> Self {
        let page = page.max(1);
        let page_size = page_size.clamp(1, MAX_LIST_PAGE_SIZE);
        self.offset = Some(page.saturating_sub(1).saturating_mul(page_size));
        self.limit = Some(page_size);
        self
    }
}

/// Hard cap for list `page_size` (Admin HTTP + MCP).
pub const MAX_LIST_PAGE_SIZE: u64 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortDir {
    Asc,
    Desc,
}

/// Query that has passed Resource Access + Record Scope attachment.
#[derive(Debug, Clone)]
pub struct SecuredQuery {
    pub(crate) scope: RecordScope,
    pub(crate) plan: QueryPlan,
}

impl SecuredQuery {
    pub fn plan(&self) -> &QueryPlan {
        &self.plan
    }

    pub fn resource_id(&self) -> &str {
        &self.plan.resource_id
    }

    pub fn scope(&self) -> &RecordScope {
        &self.scope
    }

    pub fn limit(&self) -> Option<u64> {
        match self.plan.pagination {
            Some(Pagination::Offset { limit, .. }) | Some(Pagination::Cursor { limit, .. })
                if limit > 0 =>
            {
                Some(limit)
            }
            _ => None,
        }
    }

    pub fn offset(&self) -> Option<u64> {
        match self.plan.pagination {
            Some(Pagination::Offset { start, .. }) => Some(start),
            _ => None,
        }
    }

    pub fn sort(&self) -> Option<(&str, SortDir)> {
        self.plan.sort.first().map(|s| {
            (
                s.field.as_str(),
                match s.direction {
                    SortDirection::Asc => SortDir::Asc,
                    SortDirection::Desc => SortDir::Desc,
                },
            )
        })
    }

    /// Equality filters derived from the secured plan (memory helpers / tests).
    pub fn filters(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for expr in &self.plan.filters {
            if let FilterExpr::Compare {
                field,
                op: FilterOperator::Eq,
                value,
            } = expr
            {
                out.insert(field.clone(), data_value_display(value));
            }
        }
        out
    }

    /// Substring filters derived from the secured plan.
    pub fn like_filters(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for expr in &self.plan.filters {
            if let FilterExpr::Compare {
                field,
                op: FilterOperator::Contains,
                value: DataValue::String(v),
            } = expr
            {
                out.insert(field.clone(), v.clone());
            }
        }
        out
    }

    /// System-owned equality filter (soft-delete flags, etc.).
    pub fn push_eq_filter(&mut self, field: impl Into<String>, value: DataValue) {
        self.plan
            .filters
            .push(FilterExpr::compare(field, FilterOperator::Eq, value));
    }
}

fn data_value_display(value: &DataValue) -> String {
    match value {
        DataValue::String(s) => s.clone(),
        DataValue::I64(n) => n.to_string(),
        DataValue::F64(n) => n.to_string(),
        DataValue::Bool(b) => b.to_string(),
        DataValue::Null => String::new(),
        DataValue::Json(v) => v.to_string(),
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
    /// Logical AND of two scopes (e.g. tenant ∩ dept).
    And(Box<RecordScope>, Box<RecordScope>),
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
            Self::And(a, b) => a.matches_record(data) && b.matches_record(data),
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
            Self::And(a, b) => match (a.to_condition(), b.to_condition()) {
                (None, None) => None,
                (Some(x), None) | (None, Some(x)) => Some(x),
                (Some(x), Some(y)) => Some(forge_data::Condition::And(vec![x, y])),
            },
        }
    }
}
