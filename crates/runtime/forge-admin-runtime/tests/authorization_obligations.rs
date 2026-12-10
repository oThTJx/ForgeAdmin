use forge_admin_runtime::{
    authorize_list_scope, decide_action, notes_resource, AdminPolicy, AdminPrincipal,
    AdminResourceSpec, AuthorizationDecision, FieldMask, PermissionPolicy, PolicyObligation,
    Record, RecordId, RowConstraint,
};
use forge_kernel::core::AttrMap;
use serde_json::json;

#[test]
fn undeclared_action_returns_deny_with_action_undeclared() {
    let policy = PermissionPolicy::new();
    let principal = AdminPrincipal::new("alice", ["notes.access", "notes.create"]);
    let resource = notes_resource();
    let decision = decide_action(&policy, &principal, &resource, "explode");
    assert!(!decision.allowed());
    assert_eq!(decision.reason_code, "action_undeclared");
}

#[test]
fn dept_scope_without_subtree_fails_closed_with_never_true_row_constraint() {
    let policy = PermissionPolicy::new().scope_by_dept("dept_id");
    let resource = AdminResourceSpec::new("orders", "orders.access").text_fields(["id", "dept_id"]);
    // `dept_and_sub` without a `dept_scope` attr → no subtree → None (fail closed).
    let principal = AdminPrincipal::new("alice", ["orders.access"])
        .with_attrs(AttrMap::new().set("data_scope", "dept_and_sub"));
    let decision = authorize_list_scope(&policy, &principal, &resource);
    assert!(
        !decision.allowed(),
        "missing dept subtree must fail closed, got {decision:?}"
    );
    assert_eq!(decision.reason_code, "scope_none");
    assert!(
        decision.row_constraints().any(|c| c.is_never_true()),
        "expected never-true row constraint, got {decision:?}"
    );
}

#[test]
fn field_denial_includes_hidden_field_in_field_mask() {
    let policy = PermissionPolicy::new();
    let principal = AdminPrincipal::new("alice", ["notes.access"]);
    let resource = notes_resource();
    let decision = policy.authorize_field(&principal, &resource, "internal_score");
    assert!(!decision.allowed());
    assert_eq!(decision.reason_code, "field_denied");
    let mask = decision.field_mask().expect("FieldMask obligation");
    assert!(mask.contains("internal_score"), "{mask:?}");
    assert_eq!(mask, &FieldMask::hidden(["internal_score"]));
}

#[test]
fn mandatory_audit_resources_include_require_audit() {
    let policy = PermissionPolicy::new();
    let principal = AdminPrincipal::new("alice", ["notes.access", "notes.create"]);
    let resource = notes_resource().require_audit();
    let decision = decide_action(&policy, &principal, &resource, "create");
    assert!(decision.allowed());
    assert!(decision.requires_audit());
    assert!(decision
        .obligations
        .iter()
        .any(|o| matches!(o, PolicyObligation::RequireAudit)));
}

#[test]
fn decision_builders_expose_effect_and_safe_message() {
    let deny = AuthorizationDecision::deny("action_undeclared")
        .with_safe_message("This action is not available.");
    assert_eq!(deny.effect, forge_admin_runtime::DecisionEffect::Deny);
    assert_eq!(deny.safe_message, Some("This action is not available."));

    let allow = AuthorizationDecision::allow()
        .with_obligation(PolicyObligation::RowConstraint(RowConstraint::never_true(
            "dept_id",
        )))
        .with_obligation(PolicyObligation::RequireIdempotency);
    assert!(allow.allowed());
    assert!(allow.requires_idempotency());
}

#[tokio::test]
async fn require_audit_without_sink_rejects_write() {
    use forge_admin_runtime::{AdminError, AdminRuntime, MemoryNotesStore};
    use std::sync::Arc;

    let store = Arc::new(MemoryNotesStore::new());
    let mut runtime = AdminRuntime::new(PermissionPolicy::new());
    runtime
        .register(notes_resource().require_audit(), store)
        .expect("register");

    let alice = AdminPrincipal::new("alice", ["notes.access", "notes.create"]);
    let err = runtime
        .create(
            &alice,
            "notes",
            Record {
                id: RecordId::new("n-audit"),
                data: json!({
                    "owner_id": "alice",
                    "title": "needs audit",
                    "published": false}),
            },
        )
        .await
        .expect_err("must require audit sink");
    assert!(
        matches!(err, AdminError::Message(ref m) if m.contains("RequireAudit")),
        "{err:?}"
    );
}
