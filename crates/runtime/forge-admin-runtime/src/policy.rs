use crate::error::{AdminError, AdminResult};
use crate::field_value::FieldValueParser;
use crate::query_params::UnsecuredQueryRequest;
use crate::resource::{ExecutionResource, Record, RecordScope, SecuredQuery, UserQuery};
use forge_contracts::admin::AdminResourceSpec;
use forge_data::{
    FilterExpr, FilterOperator, Pagination, Projection, QueryPlan, SortDirection, SortSpec, Value,
};
use forge_kernel::core::{
    identity_tenant, identity_tenant_context, permissions_grant, AttrMap, AuthorizationDecision,
    EntryId, FieldMask, Identity, PolicyObligation, RowConstraint, TENANT_ID_FIELD,
};

/// Actor credentials used by Admin policies (decoupled from forge-auth storage).
#[derive(Debug, Clone)]
pub struct AdminPrincipal {
    pub identity: Identity,
    pub permissions: Vec<String>,
}

impl AdminPrincipal {
    pub fn new(
        user_id: impl Into<String>,
        permissions: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            identity: Identity {
                user_id: Some(user_id.into()),
                entry: None,
                attrs: AttrMap::new(),
                perm_version: 0,
            },
            permissions: permissions.into_iter().map(Into::into).collect(),
        }
    }

    pub fn from_identity(
        identity: Identity,
        permissions: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            identity,
            permissions: permissions.into_iter().map(Into::into).collect(),
        }
    }

    pub fn with_attrs(mut self, attrs: AttrMap) -> Self {
        self.identity.attrs = attrs;
        self
    }

    pub fn with_entry(mut self, entry: impl Into<EntryId>) -> Self {
        self.identity.entry = Some(entry.into());
        self
    }

    pub fn has_permission(&self, code: &str) -> bool {
        forge_kernel::core::permissions_grant(self.permissions.iter().map(String::as_str), code)
    }

    pub fn user_id(&self) -> Option<&str> {
        self.identity.user_id.as_deref()
    }
}

fn exec_resource(spec: &AdminResourceSpec) -> ExecutionResource {
    ExecutionResource::from_admin_spec(spec)
}
/// Four-dimension hooks   named APIs, not a single `can_access` (ADR-002 / ADR-008 / ADR-013).
pub trait AdminPolicy: Send + Sync {
    fn can_access_resource(
        &self,
        principal: &AdminPrincipal,
        resource: &AdminResourceSpec,
    ) -> AuthorizationDecision;

    fn can_action(
        &self,
        principal: &AdminPrincipal,
        resource: &AdminResourceSpec,
        action: &str,
    ) -> AuthorizationDecision;

    fn record_scope(&self, principal: &AdminPrincipal, resource: &AdminResourceSpec)
        -> RecordScope;

    fn authorize_record(
        &self,
        principal: &AdminPrincipal,
        resource: &AdminResourceSpec,
        record: &Record,
    ) -> AuthorizationDecision;

    fn authorize_field(
        &self,
        principal: &AdminPrincipal,
        resource: &AdminResourceSpec,
        field: &str,
    ) -> AuthorizationDecision;

    /// Column linking a row to its owning principal. PUT replace never clears it.
    /// Override to match a different schema; defaults to `owner_id`.
    fn owner_field(&self) -> &str {
        "owner_id"
    }

    /// When `Some`, create stamps this column from identity attr `tenant`
    /// (tenant mode required). When `None`, creates must not invent a tenant.
    fn tenant_write_field(&self) -> Option<&str> {
        None
    }

    /// Resources explicitly exempt from the tenant AND-filter (single-tenant
    /// surfaces). Exempt resources are neither filtered nor stamped.
    fn tenant_exempt(&self, _resource_id: &str) -> bool {
        false
    }

    /// Resource-aware tenant stamping column.
    fn tenant_write_field_for(&self, resource_id: &str) -> Option<&str> {
        if self.tenant_exempt(resource_id) {
            None
        } else {
            self.tenant_write_field()
        }
    }

    /// Strip fields the principal may not see (ADR-013).
    ///
    /// An empty field list is fail-closed: an undeclared resource exposes no
    /// data columns (the record id remains on [`Record::id`]).
    fn project_record(
        &self,
        principal: &AdminPrincipal,
        resource: &AdminResourceSpec,
        mut record: Record,
    ) -> Record {
        use forge_contracts::admin::FieldVisibility;

        let exec = exec_resource(resource);
        let Some(obj) = record.data.as_object_mut() else {
            return record;
        };
        let allowed: std::collections::BTreeSet<&str> =
            exec.fields.iter().map(String::as_str).collect();
        let keys: Vec<String> = obj.keys().cloned().collect();
        for key in keys {
            let in_allow = is_safe_identifier(&key) && allowed.contains(key.as_str());
            let field_ok = self.authorize_field(principal, resource, &key).allowed();
            let hidden = resource.fields.iter().any(|f| {
                f.key == key
                    && (f.list == FieldVisibility::Hidden || f.detail == FieldVisibility::Hidden)
            });
            if !in_allow || !field_ok || hidden {
                obj.remove(&key);
            }
        }
        record
    }
}

/// Permission-code Policy.
///
/// Data scope is carried by the identity attr `data_scope` (materialized by the
/// role model): `all`, `dept` (`dept_id`), `dept_and_sub` (`dept_scope`),
/// `custom` (`data_scope_depts`), `self` (`owner_field`). Missing or unknown
/// values fail closed to `None`; a dept-type scope whose resource does not
/// declare `dept_field` also fails closed to `None`.
///
/// When no `data_scope` attr is present the attribute/owner fallback applies:
/// `scope_attr` match   AttrBound; otherwise owner-bound / None.
#[derive(Debug, Clone)]
pub struct PermissionPolicy {
    /// Optional attr key used as default list filter when no `data_scope` attr.
    pub scope_attr: Option<String>,
    /// Row column holding the owning department; enables dept scopes.
    pub dept_field: Option<String>,
    /// Column that ties a row to its owner when `self` scope applies.
    /// App-defined: defaults to `owner_id`, override for a different schema.
    pub owner_field: String,
    /// When `Some`, principal.entry must be in this set (ADR-010). `None` = any entry.
    pub allowed_entries: Option<Vec<String>>,
    /// When set (typically [`TENANT_ID_FIELD`]), every record scope is AND-ed with
    /// identity attr [`TENANT_ATTR`] matching that column (fail closed if attr missing).
    pub tenant_field: Option<String>,
    /// Exact resource ids or trailing-`.` prefixes exempt from tenant scoping.
    pub tenant_exempt: Vec<String>,
}

impl Default for PermissionPolicy {
    fn default() -> Self {
        Self::new()
    }
}

impl PermissionPolicy {
    pub fn new() -> Self {
        Self {
            scope_attr: None,
            dept_field: None,
            owner_field: "owner_id".into(),
            allowed_entries: None,
            tenant_field: None,
            tenant_exempt: Vec::new(),
        }
    }

    /// Enable department-subtree scope on `field` (e.g. `"dept_id"`).
    ///
    /// Only resources that declare the field are affected; subjects need a
    /// `data_scope` attr of `dept` / `dept_and_sub` / `custom` plus the matching
    /// dept attrs (`dept_id`, `dept_scope`, `data_scope_depts`, maintained by the
    /// system module).
    pub fn scope_by_dept(mut self, field: impl Into<String>) -> Self {
        self.dept_field = Some(field.into());
        self
    }

    /// Configure the owner column used for owner-scoped rows (default `owner_id`).
    pub fn owner_field(mut self, field: impl Into<String>) -> Self {
        self.owner_field = field.into();
        self
    }

    /// Configure which principal attr drives default record scope (app chooses the key).
    pub fn scope_by_attr(mut self, key: impl Into<String>) -> Self {
        self.scope_attr = Some(key.into());
        self
    }

    /// Enforce tenant column filter from identity attr [`TENANT_ATTR`] (AND with other scopes).
    pub fn enforce_tenant(mut self, field: impl Into<String>) -> Self {
        self.tenant_field = Some(field.into());
        self
    }

    /// Enforce the canonical [`TENANT_ID_FIELD`] column against [`TENANT_ATTR`].
    pub fn enforce_tenant_id(self) -> Self {
        self.enforce_tenant(TENANT_ID_FIELD)
    }

    /// Exempt single-tenant resources (exact id or trailing-`.` prefix).
    pub fn tenant_unscoped(mut self, entries: impl IntoIterator<Item = String>) -> Self {
        self.tenant_exempt = entries.into_iter().collect();
        self
    }

    fn is_tenant_exempt(&self, resource_id: &str) -> bool {
        self.tenant_exempt.iter().any(|entry| {
            if entry.ends_with('.') {
                resource_id.starts_with(entry.as_str())
            } else {
                resource_id == entry.as_str()
            }
        })
    }

    /// Global Entry allow-list for **every** resource under this policy.
    ///
    /// Prefer `AdminResourceSpec::entries` when only some resources are
    /// entry-gated; use this for a portal-wide gate.
    pub fn require_entries(mut self, entries: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.allowed_entries = Some(entries.into_iter().map(Into::into).collect());
        self
    }

    fn decide(allow: bool, reason: &'static str) -> AuthorizationDecision {
        if allow {
            AuthorizationDecision::allow()
        } else {
            AuthorizationDecision::deny(reason)
        }
    }

    fn entry_ok(&self, principal: &AdminPrincipal, resource: &ExecutionResource) -> bool {
        let entry = principal.identity.entry.as_ref().map(|e| e.as_str());
        if let Some(allowed) = &self.allowed_entries {
            let ok = match entry {
                Some(e) => allowed.iter().any(|a| a == e),
                None => false,
            };
            if !ok {
                return false;
            }
        }
        resource.entry_allowed(entry)
    }

    fn apply_tenant(
        &self,
        principal: &AdminPrincipal,
        resource: &ExecutionResource,
        base: RecordScope,
    ) -> RecordScope {
        let Some(field) = &self.tenant_field else {
            return base;
        };
        if self.is_tenant_exempt(&resource.id) {
            return base;
        }
        let platform_admin =
            permissions_grant(principal.permissions.iter().map(String::as_str), "*");
        let effective = if platform_admin {
            identity_tenant_context(&principal.identity)
        } else {
            identity_tenant(&principal.identity)
        };
        let Some(tid) = effective else {
            // Platform operators without a selected tenant read across tenants;
            // every other principal fails closed.
            return if platform_admin {
                base
            } else {
                RecordScope::None
            };
        };
        // Fail closed: a selected tenant scope requires the resource to declare
        // the tenant field. Missing field must not silently widen the scope.
        if !declared(resource, field) {
            return RecordScope::None;
        }
        RecordScope::And(
            Box::new(base),
            Box::new(RecordScope::AttrBound {
                key: field.clone(),
                value: tid.to_string(),
            }),
        )
    }
}

fn declared(resource: &ExecutionResource, field: &str) -> bool {
    resource.fields.iter().any(|f| f == field)
}

/// Comma-separated dept attr → subtree scope on `field`; empty/missing = none.
fn dept_scope(attrs: &AttrMap, key: &str, field: &str) -> RecordScope {
    let Some(raw) = attrs.get(key) else {
        return RecordScope::None;
    };
    let values: Vec<String> = raw
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if values.is_empty() {
        RecordScope::None
    } else {
        RecordScope::DeptTree {
            key: field.to_string(),
            values,
        }
    }
}

/// Owner-bound scope; fails closed when the resource does not declare the column.
fn owner_scope(
    principal: &AdminPrincipal,
    resource: &ExecutionResource,
    field: &str,
) -> RecordScope {
    if !declared(resource, field) {
        return RecordScope::None;
    }
    match principal.user_id() {
        Some(uid) => RecordScope::AttrBound {
            key: field.to_string(),
            value: uid.to_string(),
        },
        None => RecordScope::None,
    }
}

impl AdminPolicy for PermissionPolicy {
    fn can_access_resource(
        &self,
        principal: &AdminPrincipal,
        resource: &AdminResourceSpec,
    ) -> AuthorizationDecision {
        let resource = exec_resource(resource);
        if !self.entry_ok(principal, &resource) {
            return AuthorizationDecision::deny("entry_denied");
        }
        Self::decide(
            principal.has_permission(&resource.access_permission),
            "resource_access_denied",
        )
    }

    fn can_action(
        &self,
        principal: &AdminPrincipal,
        resource: &AdminResourceSpec,
        action: &str,
    ) -> AuthorizationDecision {
        let resource = exec_resource(resource);
        let Some(perm) = resource.action_permission(action) else {
            return AuthorizationDecision::deny("action_undeclared");
        };
        Self::decide(principal.has_permission(perm), "action_denied")
    }

    fn record_scope(
        &self,
        principal: &AdminPrincipal,
        resource: &AdminResourceSpec,
    ) -> RecordScope {
        let resource = exec_resource(resource);
        let attrs = &principal.identity.attrs;

        let base = match attrs.get("data_scope") {
            Some("all") => RecordScope::All,
            Some(scope @ ("dept" | "dept_and_sub" | "custom")) => {
                match self.dept_field.as_deref() {
                    Some(field) if declared(&resource, field) => {
                        let key = match scope {
                            "dept" => "dept_id",
                            "dept_and_sub" => "dept_scope",
                            _ => "data_scope_depts",
                        };
                        dept_scope(attrs, key, field)
                    }
                    _ => RecordScope::None,
                }
            }
            Some("self") => owner_scope(principal, &resource, &self.owner_field),
            Some(_) => RecordScope::None,
            // No materialized scope attr: keep the attr/owner fallback for
            // principals constructed without the system module (tests, tools).
            None => {
                if let Some(key) = &self.scope_attr {
                    match attrs.get(key) {
                        Some(value) => RecordScope::AttrBound {
                            key: key.clone(),
                            value: value.to_string(),
                        },
                        None => owner_scope(principal, &resource, &self.owner_field),
                    }
                } else {
                    owner_scope(principal, &resource, &self.owner_field)
                }
            }
        };
        self.apply_tenant(principal, &resource, base)
    }

    fn authorize_record(
        &self,
        principal: &AdminPrincipal,
        resource: &AdminResourceSpec,
        record: &Record,
    ) -> AuthorizationDecision {
        let access = self.can_access_resource(principal, resource);
        if !access.allowed() {
            return access;
        }
        let scope = self.record_scope(principal, resource);
        Self::decide(scope.matches_record(&record.data), "record_out_of_scope")
    }

    fn authorize_field(
        &self,
        principal: &AdminPrincipal,
        resource: &AdminResourceSpec,
        field: &str,
    ) -> AuthorizationDecision {
        let resource = exec_resource(resource);
        match resource.field_permission_code(field) {
            Some(code) if principal.has_permission(code) => AuthorizationDecision::allow(),
            Some(_) => AuthorizationDecision::deny("field_denied")
                .with_obligation(PolicyObligation::FieldMask(FieldMask::hidden([field]))),
            None => AuthorizationDecision::allow(),
        }
    }

    fn owner_field(&self) -> &str {
        &self.owner_field
    }

    fn tenant_write_field(&self) -> Option<&str> {
        self.tenant_field.as_deref()
    }

    fn tenant_exempt(&self, resource_id: &str) -> bool {
        self.is_tenant_exempt(resource_id)
    }
}

/// Secure a flat [`UserQuery`] by converting it to [`UnsecuredQueryRequest`].
pub fn secure_query(
    policy: &dyn AdminPolicy,
    principal: &AdminPrincipal,
    resource: &AdminResourceSpec,
    query: UserQuery,
) -> AdminResult<SecuredQuery> {
    secure_unsecured_query(policy, principal, resource, user_query_to_request(query))
}

/// Authorize, coerce, and compile an untrusted request into a [`SecuredQuery`].
///
/// Explicitly named fields that are undeclared, unsafe, or hidden are rejected
/// (fail closed) instead of being silently dropped.
pub fn secure_unsecured_query(
    policy: &dyn AdminPolicy,
    principal: &AdminPrincipal,
    resource: &AdminResourceSpec,
    request: UnsecuredQueryRequest,
) -> AdminResult<SecuredQuery> {
    let exec = exec_resource(resource);
    if request.resource_id != resource.id {
        return Err(AdminError::ResourceNotFound(request.resource_id));
    }
    let access = policy.can_access_resource(principal, resource);
    if !access.allowed() {
        return Err(AdminError::Forbidden(access.reason_code));
    }

    let scope = policy.record_scope(principal, resource);
    let allowed: std::collections::BTreeSet<&str> =
        exec.fields.iter().map(String::as_str).collect();

    let authorize_named_field = |name: &str| -> AdminResult<()> {
        if !is_safe_identifier(name) {
            return Err(AdminError::Forbidden("invalid_identifier"));
        }
        if allowed.is_empty() || !allowed.contains(name) {
            return Err(AdminError::Forbidden("field_not_declared"));
        }
        let decision = policy.authorize_field(principal, resource, name);
        if decision.allowed() {
            Ok(())
        } else {
            Err(AdminError::Forbidden(decision.reason_code))
        }
    };

    let mut filters = Vec::new();
    for expr in request.filters {
        authorize_filter_fields(&expr, &authorize_named_field)?;
        let coerced = FieldValueParser::coerce_leaf(&|f| exec.field_kind(f), expr)
            .map_err(|e| AdminError::BadRequest(e.to_string()))?;
        filters.push(coerced);
    }

    let mut sorts = Vec::new();
    for sort in request.sorts {
        authorize_named_field(&sort.field)?;
        sorts.push(sort);
    }

    let projection = Projection::Fields(
        exec.fields
            .iter()
            .filter(|f| {
                is_safe_identifier(f) && policy.authorize_field(principal, resource, f).allowed()
            })
            .cloned()
            .collect(),
    );

    let mut plan = QueryPlan {
        resource_id: resource.id.clone(),
        filters,
        sort: sorts,
        projection,
        pagination: request.pagination,
    };

    if let Some(search) = request
        .search
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        let fields: Vec<FilterExpr> = exec
            .fields
            .iter()
            .filter(|f| {
                authorize_named_field(f).is_ok()
                    && matches!(exec.field_kind(f), crate::resource::FieldKind::Text)
            })
            .map(|f| FilterExpr::contains(f.clone(), search.clone()))
            .collect();
        if !fields.is_empty() {
            plan.filters.push(FilterExpr::Or(fields));
        }
    }

    Ok(SecuredQuery { scope, plan })
}

fn user_query_to_request(query: UserQuery) -> UnsecuredQueryRequest {
    let mut filters = Vec::new();
    for (field, value) in query.filters {
        filters.push(FilterExpr::compare(
            field,
            FilterOperator::Eq,
            Value::String(value),
        ));
    }
    for (field, value) in query.like_filters {
        filters.push(FilterExpr::contains(field, value));
    }

    let mut sorts = Vec::new();
    if let Some(field) = query.sort {
        sorts.push(SortSpec {
            field,
            direction: if query.sort_desc {
                SortDirection::Desc
            } else {
                SortDirection::Asc
            },
        });
    }

    let pagination = match (query.offset, query.limit) {
        (None, None) => None,
        (start, limit) => Some(Pagination::Offset {
            start: start.unwrap_or(0),
            limit: limit.unwrap_or(0),
        }),
    };

    UnsecuredQueryRequest {
        resource_id: query.resource_id,
        filters,
        sorts,
        pagination,
        search: query.search,
    }
}

fn authorize_filter_fields(
    expr: &FilterExpr,
    authorize: &dyn Fn(&str) -> AdminResult<()>,
) -> AdminResult<()> {
    match expr {
        FilterExpr::Compare { field, .. } | FilterExpr::CompareMany { field, .. } => {
            authorize(field)
        }
        FilterExpr::And(parts) | FilterExpr::Or(parts) => {
            for part in parts {
                authorize_filter_fields(part, authorize)?;
            }
            Ok(())
        }
        FilterExpr::Not(inner) => authorize_filter_fields(inner, authorize),
    }
}

pub fn authorize_view(
    policy: &dyn AdminPolicy,
    principal: &AdminPrincipal,
    resource: &AdminResourceSpec,
    record: &Record,
) -> AdminResult<()> {
    let decision = policy.authorize_record(principal, resource, record);
    if decision.allowed() {
        Ok(())
    } else {
        Err(AdminError::Forbidden(decision.reason_code))
    }
}

/// Reject mass-assignment of undeclared or field-permission-gated keys on write.
pub fn authorize_writable_fields(
    policy: &dyn AdminPolicy,
    principal: &AdminPrincipal,
    resource: &AdminResourceSpec,
    data: &serde_json::Value,
) -> AdminResult<()> {
    let exec = exec_resource(resource);
    let Some(obj) = data.as_object() else {
        return Ok(());
    };
    let declared: std::collections::BTreeSet<&str> =
        exec.fields.iter().map(String::as_str).collect();
    for key in obj.keys() {
        if key == "id" {
            continue;
        }
        if !is_safe_identifier(key) {
            return Err(AdminError::Forbidden("invalid_identifier"));
        }
        // Fail closed: a resource must declare its fields before it accepts writes.
        if !declared.contains(key.as_str()) {
            return Err(AdminError::Forbidden("field_not_declared"));
        }
        let decision = policy.authorize_field(principal, resource, key);
        if !decision.allowed() {
            return Err(AdminError::Forbidden(decision.reason_code));
        }
    }
    Ok(())
}

/// Plain SQL identifier: ASCII letter/underscore first, then alphanumerics/underscore.
///
/// Filter, sort and write keys originate from clients; only identifiers matching
/// this shape may reach the query compiler or a write statement.
pub(crate) fn is_safe_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Overlay `patch` keys onto `base`, keeping fields not present in the patch.
pub fn merge_record_data(base: serde_json::Value, patch: serde_json::Value) -> serde_json::Value {
    let patch = patch.get("data").cloned().unwrap_or(patch);
    match (base, patch) {
        (serde_json::Value::Object(mut base_obj), serde_json::Value::Object(patch_obj)) => {
            for (k, v) in patch_obj {
                base_obj.insert(k, v);
            }
            serde_json::Value::Object(base_obj)
        }
        (_, patch) => patch,
    }
}

/// Build an explainable action decision, attaching write obligations declared on
/// the resource (`RequireAudit` / `RequireIdempotency`).
pub fn decide_action(
    policy: &dyn AdminPolicy,
    principal: &AdminPrincipal,
    resource: &AdminResourceSpec,
    action: &str,
) -> AuthorizationDecision {
    let exec = exec_resource(resource);
    let mut decision = policy.can_action(principal, resource, action);
    if !decision.allowed() {
        return decision;
    }
    if exec.require_audit {
        decision = decision.with_obligation(PolicyObligation::RequireAudit);
    }
    if exec.require_idempotency {
        decision = decision.with_obligation(PolicyObligation::RequireIdempotency);
    }
    decision
}

/// Explain list/query scope as obligations. Empty dept subtrees become a
/// never-true [`RowConstraint`] (fail closed without leaking rows).
fn scope_to_list_decision(scope: RecordScope) -> AuthorizationDecision {
    match scope {
        RecordScope::All => AuthorizationDecision::allow(),
        RecordScope::None => AuthorizationDecision::deny("scope_none").with_obligation(
            PolicyObligation::RowConstraint(RowConstraint::never_true("_")),
        ),
        RecordScope::DeptTree { key, values } if values.is_empty() => {
            AuthorizationDecision::allow().with_obligation(PolicyObligation::RowConstraint(
                RowConstraint::never_true(key),
            ))
        }
        RecordScope::DeptTree { key, values } => AuthorizationDecision::allow().with_obligation(
            PolicyObligation::RowConstraint(RowConstraint::new(key, values)),
        ),
        RecordScope::AttrBound { key, value } => AuthorizationDecision::allow().with_obligation(
            PolicyObligation::RowConstraint(RowConstraint::new(key, [value])),
        ),
        RecordScope::AttrsBound { attrs } => {
            let mut decision = AuthorizationDecision::allow();
            for (key, value) in attrs {
                decision = decision.with_obligation(PolicyObligation::RowConstraint(
                    RowConstraint::new(key, [value]),
                ));
            }
            decision
        }
        RecordScope::OwnerOnly { user_id } => AuthorizationDecision::allow().with_obligation(
            PolicyObligation::RowConstraint(RowConstraint::new("owner_id", [user_id])),
        ),
        RecordScope::And(a, b) => {
            let left = scope_to_list_decision(*a);
            if !left.allowed() {
                return left;
            }
            let right = scope_to_list_decision(*b);
            if !right.allowed() {
                return right;
            }
            let mut decision = AuthorizationDecision::allow();
            for obl in left.obligations.into_iter().chain(right.obligations) {
                decision = decision.with_obligation(obl);
            }
            decision
        }
    }
}

pub fn authorize_list_scope(
    policy: &dyn AdminPolicy,
    principal: &AdminPrincipal,
    resource: &AdminResourceSpec,
) -> AuthorizationDecision {
    scope_to_list_decision(policy.record_scope(principal, resource))
}

pub fn authorize_action(
    policy: &dyn AdminPolicy,
    principal: &AdminPrincipal,
    resource: &AdminResourceSpec,
    action: &str,
    record: Option<&Record>,
) -> AdminResult<AuthorizationDecision> {
    let decision = decide_action(policy, principal, resource, action);
    if !decision.allowed() {
        return Err(AdminError::Forbidden(decision.reason_code));
    }
    if let Some(record) = record {
        authorize_view(policy, principal, resource, record)?;
    }
    Ok(decision)
}

pub fn filter_find(
    policy: &dyn AdminPolicy,
    principal: &AdminPrincipal,
    resource: &AdminResourceSpec,
    record: Option<Record>,
) -> AdminResult<Option<Record>> {
    let Some(record) = record else {
        return Ok(None);
    };
    match authorize_view(policy, principal, resource, &record) {
        Ok(()) => Ok(Some(policy.project_record(principal, resource, record))),
        Err(AdminError::Forbidden(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

pub fn project_list(
    policy: &dyn AdminPolicy,
    principal: &AdminPrincipal,
    resource: &AdminResourceSpec,
    rows: Vec<Record>,
) -> Vec<Record> {
    rows.into_iter()
        .map(|r| policy.project_record(principal, resource, r))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AdminFieldSpec, AdminResourceSpec};
    use forge_kernel::core::{AttrMap, Identity, TENANT_ATTR};

    fn tenant_principal(tenant: &str) -> AdminPrincipal {
        AdminPrincipal::from_identity(
            Identity {
                user_id: Some("u1".into()),
                entry: None,
                attrs: AttrMap::new()
                    .set("data_scope", "all")
                    .set(TENANT_ATTR, tenant),
                perm_version: 0,
            },
            ["orders.access"],
        )
    }

    fn platform_principal(tenant: &str, context: Option<&str>) -> AdminPrincipal {
        let mut attrs = AttrMap::new()
            .set("data_scope", "all")
            .set(TENANT_ATTR, tenant);
        if let Some(context) = context {
            attrs = attrs.set(forge_kernel::core::TENANT_CONTEXT_ATTR, context);
        }
        AdminPrincipal::from_identity(
            Identity {
                user_id: Some("u1".into()),
                entry: None,
                attrs,
                perm_version: 0,
            },
            ["*"],
        )
    }

    fn business_spec() -> AdminResourceSpec {
        AdminResourceSpec::new("orders", "orders.access").field(AdminFieldSpec::text("name"))
    }

    #[test]
    fn allowlisted_resource_skips_the_tenant_filter() {
        let principal = tenant_principal("t1");
        let policy = PermissionPolicy::new()
            .enforce_tenant_id()
            .tenant_unscoped(["system.".into()]);

        let unscoped = AdminResourceSpec::new("system.roles", "system.role.access")
            .field(AdminFieldSpec::text("name"));
        assert_eq!(policy.record_scope(&principal, &unscoped), RecordScope::All);

        let scoped = business_spec();
        assert!(matches!(
            policy.record_scope(&principal, &scoped),
            RecordScope::None
        ));

        let scoped_with_field = business_spec().field(AdminFieldSpec::text(TENANT_ID_FIELD));
        assert!(matches!(
            policy.record_scope(&principal, &scoped_with_field),
            RecordScope::And(_, _)
        ));
    }

    #[test]
    fn platform_admin_reads_all_until_a_tenant_context_is_selected() {
        let policy = PermissionPolicy::new().enforce_tenant_id();
        let spec = business_spec().field(AdminFieldSpec::text(TENANT_ID_FIELD));

        let all = platform_principal("default", None);
        assert_eq!(policy.record_scope(&all, &spec), RecordScope::All);

        let scoped = platform_principal("default", Some("tenant-b"));
        assert!(matches!(
            policy.record_scope(&scoped, &spec),
            RecordScope::And(_, _)
        ));
        assert!(matches!(
            policy.record_scope(&scoped, &business_spec()),
            RecordScope::None
        ));
    }
}
