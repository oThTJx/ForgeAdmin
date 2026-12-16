//! Secure attrs + API key issue posture (Task 10).

use forge_module_system::{reject_protected_attrs, PROTECTED_ATTR_KEYS};

#[test]
fn protected_attrs_are_enumerated() {
    assert!(PROTECTED_ATTR_KEYS.contains(&"tenant"));
    assert!(PROTECTED_ATTR_KEYS.contains(&"perm_version"));
    assert!(PROTECTED_ATTR_KEYS.contains(&"dept_id"));
    assert!(PROTECTED_ATTR_KEYS.contains(&"dept_scope"));
}

#[test]
fn client_cannot_write_tenant_or_perm_version() {
    assert!(reject_protected_attrs(["nickname"]).is_ok());
    assert!(reject_protected_attrs(["tenant"])
        .unwrap_err()
        .contains("tenant"));
    assert!(reject_protected_attrs(["perm_version"])
        .unwrap_err()
        .contains("perm_version"));
}

