//! W7-5b: SCIM directory applies the plan idempotently per tenant.

use forge_module_system::scim::{MemoryScimDirectory, ScimError, ScimUser};

fn payload(external_id: &str, active: bool) -> ScimUser {
    ScimUser {
        external_id: external_id.into(),
        user_name: "ada@acme.test".into(),
        email: "ada@acme.test".into(),
        active,
    }
}

#[test]
fn repeated_provision_is_idempotent() {
    let mut dir = MemoryScimDirectory::default();
    let first = dir.apply("acme", &payload("ext-1", true)).unwrap();
    assert_eq!(first.action, "create");
    assert!(!first.revoke_sessions);

    let again = dir.apply("acme", &payload("ext-1", true)).unwrap();
    assert_eq!(again.action, "update");
    assert_eq!(again.user_id, first.user_id);
    assert_eq!(dir.len(), 1);
}

#[test]
fn deactivation_flags_session_revocation() {
    let mut dir = MemoryScimDirectory::default();
    let created = dir.apply("acme", &payload("ext-1", true)).unwrap();
    let off = dir.apply("acme", &payload("ext-1", false)).unwrap();
    assert_eq!(off.action, "deactivate");
    assert!(off.revoke_sessions);
    assert_eq!(off.user_id, created.user_id);
    assert!(!dir.record("acme", "ext-1").unwrap().active);
    // Replaying the same deactivation stays idempotent.
    let again = dir.apply("acme", &payload("ext-1", false)).unwrap();
    assert_eq!(again.action, "deactivate");
    assert!(again.revoke_sessions);
}

#[test]
fn tenants_never_share_an_external_id() {
    let mut dir = MemoryScimDirectory::default();
    let a = dir.apply("acme", &payload("ext-1", true)).unwrap();
    let b = dir.apply("other", &payload("ext-1", true)).unwrap();
    assert_ne!(a.user_id, b.user_id);
    assert_eq!(dir.len(), 2);
    dir.apply("other", &payload("ext-1", false)).unwrap();
    assert!(dir.record("acme", "ext-1").unwrap().active);
    assert!(!dir.record("other", "ext-1").unwrap().active);
}

#[test]
fn missing_identity_fields_fail_closed() {
    let mut dir = MemoryScimDirectory::default();
    assert_eq!(
        dir.apply("", &payload("ext-1", true)),
        Err(ScimError::MissingTenant)
    );
    assert_eq!(
        dir.apply("acme", &payload("  ", true)),
        Err(ScimError::MissingExternalId)
    );
    assert_eq!(dir.len(), 0);
}
