//! Bootstrap-account / last-super-admin protection + scope escalation guards.

use forge_kernel::core::AttrMap;
use forge_module_system::{
    is_builtin_user, reject_protected_attrs, validate_scope_escalation,
    would_remove_last_super_admin, DataScope, PROTECTED_ATTR_KEYS, SCOPE_ATTR, SCOPE_DEPTS_ATTR,
};

/// `builtin_user_protected` is an account-level rule for the seeded bootstrap
/// account — it is unrelated to the removed `builtin` role column.
#[test]
fn admin_user_is_the_bootstrap_account() {
    assert!(is_builtin_user("admin"));
    assert!(!is_builtin_user("alice"));
}

#[test]
fn last_super_admin_cannot_be_removed() {
    assert!(would_remove_last_super_admin(
        &["admin".into()],
        "admin",
        false
    ));
    assert!(!would_remove_last_super_admin(
        &["admin".into()],
        "admin",
        true
    ));
    assert!(!would_remove_last_super_admin(
        &["admin".into(), "ops".into()],
        "admin",
        false
    ));
}

#[test]
fn non_super_target_never_trips_last_super_guard() {
    // An account that is not a super admin cannot be "the last" one, even when
    // the deployment currently has no super admins at all.
    assert!(!would_remove_last_super_admin(&[], "bob", false));
    assert!(!would_remove_last_super_admin(
        &["ops".into()],
        "bob",
        false
    ));
}

#[test]
fn scope_escalation_is_rejected() {
    let mut attrs = AttrMap::new();
    attrs.insert("data_scope", "dept");
    attrs.insert("dept_scope", "d1,d2");
    assert!(validate_scope_escalation(
        &["system.role.update".into()],
        &attrs,
        DataScope::Dept,
        &[]
    )
    .is_ok());
    assert!(
        validate_scope_escalation(&["system.role.update".into()], &attrs, DataScope::All, &[])
            .is_err()
    );
    assert!(validate_scope_escalation(
        &["system.role.update".into()],
        &attrs,
        DataScope::Custom,
        &["d1".into()]
    )
    .is_ok());
    assert!(validate_scope_escalation(
        &["system.role.update".into()],
        &attrs,
        DataScope::Custom,
        &["d9".into()]
    )
    .is_err());
    assert!(validate_scope_escalation(&["*".into()], &AttrMap::new(), DataScope::All, &[]).is_ok());
}

#[test]
fn data_scope_attrs_are_server_owned() {
    assert!(PROTECTED_ATTR_KEYS.contains(&SCOPE_ATTR));
    assert!(PROTECTED_ATTR_KEYS.contains(&SCOPE_DEPTS_ATTR));
    assert!(reject_protected_attrs([SCOPE_ATTR]).is_err());
    assert!(reject_protected_attrs([SCOPE_DEPTS_ATTR]).is_err());
}

