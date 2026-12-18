//! W7-5: SCIM idempotency, JIT tenant binding and MFA policy.

use forge_module_system::scim::{
    jit_decide, plan_scim_user, MfaPolicy, MfaRequirement, ScimError, ScimUser, JitDecision,
};

fn user(external_id: &str, active: bool) -> ScimUser {
    ScimUser {
        external_id: external_id.into(),
        user_name: "ada@acme.test".into(),
        email: "ada@acme.test".into(),
        active,
    }
}

#[test]
fn scim_create_is_idempotent_by_external_id() {
    let first = plan_scim_user(&[], &user("ext-1", true)).unwrap();
    assert_eq!(first.action, "create");
    assert!(first.must_revoke_sessions == false);

    let existing = vec![user("ext-1", true)];
    let again = plan_scim_user(&existing, &user("ext-1", true)).unwrap();
    assert_eq!(again.action, "update");

    assert_eq!(
        plan_scim_user(&existing, &user("", true)),
        Err(ScimError::MissingExternalId)
    );
}

#[test]
fn scim_deactivation_revokes_sessions() {
    let existing = vec![user("ext-1", true)];
    let plan = plan_scim_user(&existing, &user("ext-1", false)).unwrap();
    assert_eq!(plan.action, "deactivate");
    assert!(plan.must_revoke_sessions);
    // Already inactive: still idempotent, still revokes.
    let again = plan_scim_user(&vec![user("ext-1", false)], &user("ext-1", false)).unwrap();
    assert_eq!(again.action, "deactivate");
    assert!(again.must_revoke_sessions);
}

#[test]
fn jit_only_provisions_members_of_the_bound_tenant() {
    assert_eq!(
        jit_decide("acme", "acme.test", "ada@acme.test", false),
        JitDecision::Provision("acme".into())
    );
    assert_eq!(
        jit_decide("acme", "acme.test", "eve@other.test", false),
        JitDecision::RejectDomain
    );
    assert_eq!(
        jit_decide("acme", "acme.test", "ada@acme.test", true),
        JitDecision::ExistingMember
    );
    assert_eq!(
        jit_decide("", "acme.test", "ada@acme.test", false),
        JitDecision::RejectNoTenant
    );
}

#[test]
fn mfa_policy_separates_members_from_platform_admins() {
    let policy = MfaPolicy {
        members_required: true,
        platform_admins_required: true,
    };
    assert_eq!(
        policy.requirement(true),
        MfaRequirement::PlatformAdminStepUp
    );
    assert_eq!(policy.requirement(false), MfaRequirement::MemberEnrollment);

    let relaxed = MfaPolicy {
        members_required: false,
        platform_admins_required: true,
    };
    assert_eq!(relaxed.requirement(false), MfaRequirement::None);
    assert_eq!(
        relaxed.requirement(true),
        MfaRequirement::PlatformAdminStepUp
    );
}
