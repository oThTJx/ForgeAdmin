//! Unified data authorization: row predicates and field masking (W8-3).
//!
//! Every predicate starts with tenant isolation; a broader data scope can only
//! ever remove additional clauses, never the tenant one. Masking is ranked by
//! scope so the same rule applies to list, detail and export paths.

use crate::role_model::DataScope;
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor {
    pub user_id: String,
    pub tenant_id: String,
    pub dept_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowPredicate {
    pub sql: String,
    pub params: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SensitiveField {
    Email,
    Phone,
    IdCard,
}

impl SensitiveField {
    fn key(self) -> &'static str {
        match self {
            Self::Email => "email",
            Self::Phone => "phone",
            Self::IdCard => "id_card",
        }
    }
}

/// `tenant_id = $1 AND …`; the additional clause depends on the data scope.
pub fn visible_rows(
    actor: &Actor,
    scope: DataScope,
    custom_ids: &BTreeSet<String>,
) -> RowPredicate {
    let mut sql = String::from("tenant_id = $1");
    let mut params = vec![actor.tenant_id.clone()];
    match scope {
        DataScope::All => {}
        DataScope::SelfOnly => {
            sql.push_str(" AND user_id = $2");
            params.push(actor.user_id.clone());
        }
        DataScope::Dept | DataScope::DeptAndSub => {
            sql.push_str(" AND dept_id = ANY($2)");
            if let Some(first) = actor.dept_ids.first() {
                params.push(first.clone());
            } else {
                // No departments means no rows, never all rows.
                sql.push_str(" AND FALSE");
            }
        }
        DataScope::Custom => {
            match custom_ids.iter().next() {
                Some(first) => {
                    sql.push_str(" AND scope_id = ANY($2)");
                    params.push(first.clone());
                }
                None => sql.push_str(" AND FALSE"),
            }
        }
    }
    RowPredicate { sql, params }
}

/// Replace sensitive values with `***` unless the actor has tenant-wide scope.
pub fn mask_fields(mut row: Value, scope: DataScope, fields: &[SensitiveField]) -> Value {
    if scope == DataScope::All {
        return row;
    }
    if let Some(object) = row.as_object_mut() {
        for field in fields {
            if let Some(slot) = object.get_mut(field.key()) {
                *slot = Value::String("***".to_string());
            }
        }
    }
    row
}

/// Materialized scope of an account, read from its attrs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActorScope {
    pub scope: DataScope,
    pub dept_ids: Vec<String>,
}

/// Missing attrs mean "no restriction" (legacy accounts and platform admins);
/// an unparsable scope fails closed to `SelfOnly`, matching `authz_sync`.
pub fn scope_from_attrs(attrs: &forge_kernel::core::AttrMap) -> ActorScope {
    let scope = match attrs.get(crate::role_model::SCOPE_ATTR) {
        Some(raw) => DataScope::parse_or_self(raw),
        None => DataScope::All,
    };
    let dept_ids = attrs
        .get(crate::role_model::SCOPE_DEPTS_ATTR)
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .collect();
    ActorScope { scope, dept_ids }
}

/// Whether one membership row is visible to the actor under its data scope.
pub fn membership_visible(
    actor: &ActorScope,
    actor_user_id: &str,
    row: &crate::catalog::UserTenantMembership,
) -> bool {
    match actor.scope {
        DataScope::All => true,
        DataScope::SelfOnly => row.user_id == actor_user_id,
        // Sub-department expansion is not modeled yet: a dept scope sees exactly
        // the listed departments plus the actor.
        DataScope::Dept | DataScope::DeptAndSub | DataScope::Custom => {
            row.user_id == actor_user_id
                || row
                    .dept_id
                    .as_deref()
                    .is_some_and(|dept| actor.dept_ids.iter().any(|id| id == dept))
        }
    }
}

/// Department ids of `roots` plus every descendant (`DeptAndSub`).
///
/// Cycles are impossible in a well-formed tree; a malformed parent chain simply
/// stops expanding instead of looping.
pub fn expand_dept_subtree(
    roots: &[String],
    depts: &[crate::catalog::DeptRecord],
) -> Vec<String> {
    let mut out: Vec<String> = roots.to_vec();
    let mut frontier: Vec<String> = roots.to_vec();
    while let Some(parent) = frontier.pop() {
        for dept in depts {
            if dept.parent_id.as_deref() == Some(parent.as_str()) && !out.contains(&dept.id) {
                out.push(dept.id.clone());
                frontier.push(dept.id.clone());
            }
        }
    }
    out
}

/// Mask the personal fields inside a serialized user's `attrs` for every scope
/// narrower than `All`. Idempotent, so list/detail/export can all call it.
pub fn mask_user_attrs(mut user: Value, scope: DataScope) -> Value {
    if scope == DataScope::All {
        return user;
    }
    if let Some(attrs) = user.get_mut("attrs").and_then(Value::as_object_mut) {
        for key in ["email", "phone", "id_card"] {
            if attrs.contains_key(key) {
                attrs.insert(key.to_string(), Value::String("***".into()));
            }
        }
    }
    user
}
