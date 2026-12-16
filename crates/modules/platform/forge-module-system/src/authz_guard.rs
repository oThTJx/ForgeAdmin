//! Role / user mutation guards — prevent mass-assignment privilege escalation.

use crate::dept_scope::DEPT_SCOPE_ATTR;
use crate::role_model::{DataScope, SCOPE_ATTR, SCOPE_DEPTS_ATTR};
use forge_kernel::core::{permissions_grant, AttrMap};
use std::collections::BTreeSet;

/// Bootstrap administrator account id (seeded by the host). Never deletable,
/// and its privileged fields (status / roles / dept / username) are frozen.
///
/// This is an **account-level** protection of the seeded root account, not a
/// role flag: the `builtin` role column is gone and tenant administrators are
/// ordinary members holding a product system role.
pub const BUILTIN_USER_ID: &str = "admin";

/// Whether `id` is the bootstrap administrator account.
pub fn is_builtin_user(id: &str) -> bool {
    id == BUILTIN_USER_ID
}

/// Whether taking `target` out of the super-administrator set would leave the
/// deployment with no super administrator at all.
///
/// The set is **deployment-wide** (ruling R12), not per tenant: tenant isolation
/// confines ordinary records, but a super administrator is a platform role, so a
/// tenant may lose its only super while another tenant still has one.
///
/// `remains_super` short-circuits the check when the caller already knows the
/// account keeps platform authority. A target that is not currently a super
/// administrator (absent from `supers`) never trips the guard — otherwise an
/// ordinary update would be rejected on a deployment whose super-admin set is
/// already empty.
pub fn would_remove_last_super_admin(supers: &[String], target: &str, remains_super: bool) -> bool {
    if remains_super || !supers.iter().any(|id| id == target) {
        return false;
    }
    supers.iter().filter(|id| id.as_str() != target).count() == 0
}

/// True when `actor` may exercise every permission in `needed`.
pub fn actor_covers<'a, A, N>(actor: A, needed: N) -> bool
where
    A: IntoIterator<Item = &'a str>,
    N: IntoIterator<Item = &'a str>,
{
    let actor: Vec<&str> = actor.into_iter().collect();
    if permissions_grant(actor.iter().copied(), "*") {
        return true;
    }
    needed
        .into_iter()
        .all(|code| permissions_grant(actor.iter().copied(), code))
}

/// Reject a role data scope wider than the actor's own (or departments the
/// actor cannot see).
///
/// The actor's scope is its materialized [`SCOPE_ATTR`]; a missing/invalid attr
/// fails closed to [`DataScope::SelfOnly`]. `dept_ids` only matter for
/// [`DataScope::Custom`], where the actor must already see every department
/// (its `dept_scope` subtree) unless it holds `*`.
pub fn validate_scope_escalation(
    actor_permissions: &[String],
    actor_attrs: &AttrMap,
    requested: DataScope,
    dept_ids: &[String],
) -> Result<(), String> {
    if permissions_grant(actor_permissions.iter().map(String::as_str), "*") {
        return Ok(());
    }
    let actor = actor_attrs
        .get(SCOPE_ATTR)
        .and_then(DataScope::parse)
        .unwrap_or(DataScope::SelfOnly);
    if requested.rank() > actor.rank() {
        return Err("scope_escalation".into());
    }
    if requested == DataScope::Custom && actor != DataScope::All {
        let allowed: BTreeSet<&str> = actor_attrs
            .get(DEPT_SCOPE_ATTR)
            .map(|raw| {
                raw.split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        if dept_ids.iter().any(|id| !allowed.contains(id.as_str())) {
            return Err("dept_out_of_scope".into());
        }
    }
    Ok(())
}

/// Rules for mutating another (or self) user account's privileged fields.
pub struct UserMutationCheck<'a> {
    pub actor_id: &'a str,
    pub actor_permissions: &'a [String],
    pub target_id: &'a str,
    pub changing_roles: bool,
    pub changing_status: bool,
    pub changing_tenant: bool,
    pub resulting_permissions: &'a [String],
}

pub fn validate_user_mutation(check: UserMutationCheck<'_>) -> Result<(), String> {
    let self_edit = check.actor_id == check.target_id;
    if self_edit && (check.changing_roles || check.changing_status || check.changing_tenant) {
        return Err("cannot change own roles, status, or tenant".into());
    }
    if (check.changing_roles || check.changing_tenant)
        && !actor_covers(
            check.actor_permissions.iter().map(|s| s.as_str()),
            check.resulting_permissions.iter().map(|s| s.as_str()),
        )
    {
        return Err("cannot assign roles/permissions beyond your own".into());
    }
    Ok(())
}

/// Attr keys clients may not write (server-owned / privilege surface).
pub const PROTECTED_ATTR_KEYS: &[&str] = &[
    "tenant",
    forge_kernel::core::TENANT_CONTEXT_ATTR,
    SCOPE_ATTR,
    SCOPE_DEPTS_ATTR,
    "perm_version",
    crate::dept_scope::DEPT_ATTR,
    crate::dept_scope::DEPT_SCOPE_ATTR,
];

/// Deny when a write payload includes server-owned attrs.
pub fn reject_protected_attrs<'a, I>(keys: I) -> Result<(), String>
where
    I: IntoIterator<Item = &'a str>,
{
    for key in keys {
        if PROTECTED_ATTR_KEYS.contains(&key) {
            return Err(format!("attribute `{key}` is not writable"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attrs(scope: &str, depts: &str) -> AttrMap {
        let mut attrs = AttrMap::new();
        attrs.insert(SCOPE_ATTR, scope);
        attrs.insert(DEPT_SCOPE_ATTR, depts);
        attrs
    }

    #[test]
    fn scope_may_not_exceed_actor() {
        let actor = attrs("dept", "d1,d2");
        assert!(validate_scope_escalation(
            &["system.role.update".into()],
            &actor,
            DataScope::Dept,
            &[]
        )
        .is_ok());
        assert_eq!(
            validate_scope_escalation(&["system.role.update".into()], &actor, DataScope::All, &[])
                .unwrap_err(),
            "scope_escalation"
        );
        assert!(validate_scope_escalation(
            &["system.role.update".into()],
            &actor,
            DataScope::Custom,
            &["d1".into()]
        )
        .is_ok());
        assert_eq!(
            validate_scope_escalation(
                &["system.role.update".into()],
                &actor,
                DataScope::Custom,
                &["d9".into()]
            )
            .unwrap_err(),
            "dept_out_of_scope"
        );
        assert!(
            validate_scope_escalation(&["*".into()], &AttrMap::new(), DataScope::All, &[]).is_ok()
        );
    }

    #[test]
    fn missing_actor_scope_fails_closed_to_self() {
        assert_eq!(
            validate_scope_escalation(
                &["system.role.update".into()],
                &AttrMap::new(),
                DataScope::Dept,
                &[]
            )
            .unwrap_err(),
            "scope_escalation"
        );
        assert!(validate_scope_escalation(
            &["system.role.update".into()],
            &AttrMap::new(),
            DataScope::SelfOnly,
            &[]
        )
        .is_ok());
    }

    #[test]
    fn rejects_self_role_escalation() {
        let perms = vec!["system.user.update".into()];
        let err = validate_user_mutation(UserMutationCheck {
            actor_id: "u1",
            actor_permissions: &perms,
            target_id: "u1",
            changing_roles: true,
            changing_status: false,
            changing_tenant: false,
            resulting_permissions: &["*".into()],
        })
        .unwrap_err();
        assert!(err.contains("own"));
    }

    #[test]
    fn rejects_assigning_beyond_actor() {
        let perms = vec!["system.user.update".into()];
        let err = validate_user_mutation(UserMutationCheck {
            actor_id: "admin",
            actor_permissions: &perms,
            target_id: "other",
            changing_roles: true,
            changing_status: false,
            changing_tenant: false,
            resulting_permissions: &["*".into()],
        })
        .unwrap_err();
        assert!(err.contains("beyond"));
    }

    #[test]
    fn rejects_protected_attr_writes() {
        assert!(reject_protected_attrs(["locale"]).is_ok());
        let err = reject_protected_attrs(["tenant"]).unwrap_err();
        assert!(err.contains("tenant"));
        assert!(reject_protected_attrs(["perm_version"]).is_err());
        assert!(reject_protected_attrs([crate::dept_scope::DEPT_ATTR]).is_err());
    }
}
