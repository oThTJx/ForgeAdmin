use crate::error::{AdminError, AdminResult};
use crate::resource::{Record, RecordScope, ResourceDefinition, SecuredQuery, UserQuery};
use forge_core::{AttrMap, AuthorizationDecision, EntryId, Identity};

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
        self.permissions.iter().any(|p| p == code || p == "*")
    }

    pub fn user_id(&self) -> Option<&str> {
        self.identity.user_id.as_deref()
    }
}

/// Four-dimension hooks — named APIs, not a single `can_access` (ADR-002 / ADR-008).
pub trait AdminPolicy: Send + Sync {
    fn can_access_resource(
        &self,
        principal: &AdminPrincipal,
        resource: &ResourceDefinition,
    ) -> AuthorizationDecision;

    fn can_action(
        &self,
        principal: &AdminPrincipal,
        resource: &ResourceDefinition,
        action: &str,
    ) -> AuthorizationDecision;

    fn record_scope(
        &self,
        principal: &AdminPrincipal,
        resource: &ResourceDefinition,
    ) -> RecordScope;

    fn authorize_record(
        &self,
        principal: &AdminPrincipal,
        resource: &ResourceDefinition,
        record: &Record,
    ) -> AuthorizationDecision;
}

/// Permission-code Policy.
///
/// Data scope: if principal has `{resource}.scope.all` → All;
/// else if `scope_attr` is set and principal has that attr → AttrBound;
/// else OwnerOnly / None.
#[derive(Debug, Clone)]
pub struct PermissionPolicy {
    pub scope_all_suffix: &'static str,
    /// Optional attr key used as default list filter (app-defined, e.g. `"tenant"`).
    pub scope_attr: Option<String>,
}

impl Default for PermissionPolicy {
    fn default() -> Self {
        Self::new()
    }
}

impl PermissionPolicy {
    pub fn new() -> Self {
        Self {
            scope_all_suffix: "scope.all",
            scope_attr: None,
        }
    }

    /// Configure which principal attr drives default record scope (app chooses the key).
    pub fn scope_by_attr(mut self, key: impl Into<String>) -> Self {
        self.scope_attr = Some(key.into());
        self
    }

    fn decide(allow: bool, reason: &'static str) -> AuthorizationDecision {
        if allow {
            AuthorizationDecision::Allow
        } else {
            AuthorizationDecision::Deny {
                reason_code: reason,
            }
        }
    }
}

impl AdminPolicy for PermissionPolicy {
    fn can_access_resource(
        &self,
        principal: &AdminPrincipal,
        resource: &ResourceDefinition,
    ) -> AuthorizationDecision {
        Self::decide(
            principal.has_permission(&resource.access_permission),
            "resource_access_denied",
        )
    }

    fn can_action(
        &self,
        principal: &AdminPrincipal,
        resource: &ResourceDefinition,
        action: &str,
    ) -> AuthorizationDecision {
        let Some(perm) = resource.action_permission(action) else {
            return AuthorizationDecision::Deny {
                reason_code: "action_undeclared",
            };
        };
        Self::decide(principal.has_permission(perm), "action_denied")
    }

    fn record_scope(
        &self,
        principal: &AdminPrincipal,
        resource: &ResourceDefinition,
    ) -> RecordScope {
        let all_code = format!("{}.{}", resource.id, self.scope_all_suffix);
        if principal.has_permission(&all_code) {
            return RecordScope::All;
        }
        if let Some(key) = &self.scope_attr {
            if let Some(value) = principal.identity.attrs.get(key) {
                return RecordScope::AttrBound {
                    key: key.clone(),
                    value: value.to_string(),
                };
            }
        }
        match principal.user_id() {
            Some(uid) => RecordScope::OwnerOnly {
                user_id: uid.to_string(),
            },
            None => RecordScope::None,
        }
    }

    fn authorize_record(
        &self,
        principal: &AdminPrincipal,
        resource: &ResourceDefinition,
        record: &Record,
    ) -> AuthorizationDecision {
        let access = self.can_access_resource(principal, resource);
        if !access.allowed() {
            return access;
        }
        let scope = self.record_scope(principal, resource);
        Self::decide(scope.matches_record(&record.data), "record_out_of_scope")
    }
}

pub fn secure_query(
    policy: &dyn AdminPolicy,
    principal: &AdminPrincipal,
    resource: &ResourceDefinition,
    query: UserQuery,
) -> AdminResult<SecuredQuery> {
    if query.resource_id != resource.id {
        return Err(AdminError::ResourceNotFound(query.resource_id));
    }
    match policy.can_access_resource(principal, resource) {
        AuthorizationDecision::Allow => {}
        AuthorizationDecision::Deny { reason_code } => {
            return Err(AdminError::Forbidden(reason_code));
        }
    }
    let scope = policy.record_scope(principal, resource);
    Ok(SecuredQuery {
        resource_id: resource.id.clone(),
        scope,
        limit: query.limit,
    })
}

pub fn authorize_view(
    policy: &dyn AdminPolicy,
    principal: &AdminPrincipal,
    resource: &ResourceDefinition,
    record: &Record,
) -> AdminResult<()> {
    match policy.authorize_record(principal, resource, record) {
        AuthorizationDecision::Allow => Ok(()),
        AuthorizationDecision::Deny { reason_code } => Err(AdminError::Forbidden(reason_code)),
    }
}

pub fn authorize_action(
    policy: &dyn AdminPolicy,
    principal: &AdminPrincipal,
    resource: &ResourceDefinition,
    action: &str,
    record: Option<&Record>,
) -> AdminResult<()> {
    match policy.can_action(principal, resource, action) {
        AuthorizationDecision::Allow => {}
        AuthorizationDecision::Deny { reason_code } => {
            return Err(AdminError::Forbidden(reason_code));
        }
    }
    if let Some(record) = record {
        authorize_view(policy, principal, resource, record)?;
    }
    Ok(())
}

pub fn filter_find(
    policy: &dyn AdminPolicy,
    principal: &AdminPrincipal,
    resource: &ResourceDefinition,
    record: Option<Record>,
) -> AdminResult<Option<Record>> {
    let Some(record) = record else {
        return Ok(None);
    };
    match authorize_view(policy, principal, resource, &record) {
        Ok(()) => Ok(Some(record)),
        Err(AdminError::Forbidden(_)) => Ok(None),
        Err(e) => Err(e),
    }
}
