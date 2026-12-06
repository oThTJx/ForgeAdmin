//! Role / user mutation guards — prevent mass-assignment privilege escalation.

use forge_kernel::core::permissions_grant;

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

/// Validate role permission grants before persist.
///
/// - every code must be in the published catalog (or `"*"`)
/// - `"*"` and every other code must be coverable by the actor
pub fn validate_role_permissions(
    actor_permissions: &[String],
    published: &[String],
    grants: &[String],
) -> Result<(), String> {
    let published_set: std::collections::BTreeSet<&str> =
        published.iter().map(|s| s.as_str()).collect();
    for code in grants {
        if code == "*" {
            continue;
        }
        if !published_set.contains(code.as_str()) {
            return Err(format!("unknown permission code: {code}"));
        }
    }
    if !actor_covers(
        actor_permissions.iter().map(|s| s.as_str()),
        grants.iter().map(|s| s.as_str()),
    ) {
        return Err("cannot grant permissions beyond your own".into());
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
    if check.changing_roles || check.changing_tenant {
        if !actor_covers(
            check.actor_permissions.iter().map(|s| s.as_str()),
            check.resulting_permissions.iter().map(|s| s.as_str()),
        ) {
            return Err("cannot assign roles/permissions beyond your own".into());
        }
    }
    Ok(())
}

/// Attr keys clients may not write (server-owned / privilege surface).
pub const PROTECTED_ATTR_KEYS: &[&str] = &[
    "tenant",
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

    #[test]
    fn rejects_unknown_and_star_without_star() {
        let published = vec!["a.read".into(), "a.write".into(), "*".into()];
        let actor = vec!["a.read".into()];
        assert!(validate_role_permissions(&actor, &published, &["a.read".into()]).is_ok());
        assert!(validate_role_permissions(&actor, &published, &["a.write".into()]).is_err());
        assert!(validate_role_permissions(&actor, &published, &["*".into()]).is_err());
        assert!(validate_role_permissions(&actor, &published, &["nope".into()]).is_err());
        let admin = vec!["*".into()];
        assert!(validate_role_permissions(&admin, &published, &["*".into()]).is_ok());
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
