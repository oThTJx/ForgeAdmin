//! W7-4: tenant lifecycle state machine, retention and export scope.

use forge_module_system::tenant_lifecycle::{
    can_purge, cancel_delete, export_plan, login_allowed, next_status, request_delete, resume,
    suspend, LifecycleAction, LifecycleError, LifecycleState,
};
use forge_module_system::{TenantRecord, TenantStatus};

const DAY: u64 = 86_400;

/// The HTTP lifecycle endpoints share one mapping; every transition and every
/// rejection is specified here so the handlers stay thin.
#[test]
fn http_lifecycle_actions_map_statuses_and_reject_invalid_transitions() {
    let now = 10_000;
    assert_eq!(
        next_status(TenantStatus::Active, LifecycleAction::Suspend, now, 30).unwrap(),
        TenantStatus::Suspended
    );
    assert_eq!(
        next_status(TenantStatus::Suspended, LifecycleAction::Resume, now, 30).unwrap(),
        TenantStatus::Active
    );
    assert_eq!(
        next_status(
            TenantStatus::Active,
            LifecycleAction::RequestDelete,
            now,
            30
        )
        .unwrap(),
        TenantStatus::PendingDeletion
    );
    assert_eq!(
        next_status(
            TenantStatus::PendingDeletion,
            LifecycleAction::CancelDelete,
            now,
            30
        )
        .unwrap(),
        TenantStatus::Active
    );
    // Suspend/resume are not deletion, and a pending tenant cannot be suspended.
    assert_eq!(
        next_status(
            TenantStatus::PendingDeletion,
            LifecycleAction::Resume,
            now,
            30
        ),
        Err(LifecycleError::InvalidTransition)
    );
    assert_eq!(
        next_status(TenantStatus::Active, LifecycleAction::CancelDelete, now, 30),
        Err(LifecycleError::InvalidTransition)
    );
    // Zero retention is a configuration error, never "delete now".
    assert_eq!(
        next_status(TenantStatus::Active, LifecycleAction::RequestDelete, now, 0),
        Err(LifecycleError::InvalidRetention)
    );
}

#[test]
fn suspension_blocks_login_but_keeps_the_row() {
    let active = LifecycleState::Active;
    assert!(login_allowed(active));
    let suspended = suspend(active).unwrap();
    assert_eq!(suspended, LifecycleState::Suspended);
    assert!(!login_allowed(suspended));
    assert_eq!(resume(suspended).unwrap(), LifecycleState::Active);
    assert_eq!(
        suspend(LifecycleState::Archived),
        Err(LifecycleError::InvalidTransition)
    );
}

#[test]
fn deletion_waits_for_the_retention_window_and_can_be_cancelled() {
    let pending = request_delete(LifecycleState::Active, 1_000, 30).unwrap();
    let LifecycleState::PendingDeletion { delete_after_unix } = pending else {
        panic!("expected pending deletion");
    };
    assert_eq!(delete_after_unix, 1_000 + 30 * DAY);
    assert!(!can_purge(pending, 1_000 + 29 * DAY));
    assert!(can_purge(pending, 1_000 + 30 * DAY));
    assert!(!login_allowed(pending));
    assert_eq!(cancel_delete(pending).unwrap(), LifecycleState::Active);
}

#[test]
fn invalid_transitions_fail_closed() {
    assert_eq!(
        request_delete(LifecycleState::Archived, 0, 30),
        Err(LifecycleError::InvalidTransition)
    );
    assert_eq!(
        resume(LifecycleState::Active),
        Err(LifecycleError::InvalidTransition)
    );
    assert_eq!(
        request_delete(LifecycleState::Active, 0, 0),
        Err(LifecycleError::InvalidRetention)
    );
}

#[test]
fn export_is_scoped_to_the_requested_tenant() {
    let plan = export_plan("acme");
    assert_eq!(plan.tenant_id, "acme");
    assert!(plan.tables.iter().all(|table| !table.contains('*')));
    assert!(plan
        .tables
        .iter()
        .any(|table| table == "forge_user_tenants"));
    // The plan is a filter, never a cross-tenant dump.
    assert!(plan.predicate.contains("tenant_id = $1"));
}

fn membership(user: &str, tenant: &str) -> forge_module_system::UserTenantMembership {
    forge_module_system::UserTenantMembership {
        user_id: user.into(),
        scope: forge_module_system::RoleScope::Tenant,
        tenant_id: Some(tenant.into()),
        role_ids: vec![],
        dept_id: None,
        permissions: vec![],
        status: forge_module_system::MembershipStatus::Active,
        created_at_unix_ms: 0,
    }
}

fn instance(id: &str, tenant: &str) -> forge_module_system::TenantProductInstance {
    forge_module_system::TenantProductInstance {
        id: id.into(),
        tenant_id: tenant.into(),
        product_id: "mall".into(),
        status: forge_module_system::TenantProductStatus::Active,
        assigned_at_unix_ms: 0,
        updated_at_unix_ms: 0,
    }
}

#[test]
fn archive_contains_only_the_requested_tenant() {
    use forge_admin_runtime::{AuditDataScope, AuditEntry};
    fn audit_row(tenant: &str, scope: AuditDataScope, id: &str) -> AuditEntry {
        AuditEntry {
            id: id.into(),
            at_unix: 1,
            actor_user_id: Some("root".into()),
            resource_id: "system.users".into(),
            record_id: Some("u-1".into()),
            action: "update".into(),
            before: None,
            after: None,
            data_scope: scope,
            tenant_id: Some(tenant.into()),
        }
    }
    fn entitlement(id: &str) -> forge_module_system::entitlement::EntitlementSnapshot {
        forge_module_system::entitlement::EntitlementSnapshot {
            tenant_product_id: id.into(),
            features: Default::default(),
            quotas: Default::default(),
            trial_ends_at_unix: None,
            status: forge_module_system::entitlement::EntitlementStatus::Active,
        }
    }
    let archive = forge_module_system::tenant_lifecycle::build_archive(
        "acme".into(),
        vec![membership("u-1", "acme"), membership("u-2", "other")],
        vec![
            instance("acme:mall", "acme"),
            instance("other:mall", "other"),
        ],
        vec![
            audit_row("acme", AuditDataScope::Tenant, "a-1"),
            audit_row("acme", AuditDataScope::Deployment, "a-2"),
            audit_row("other", AuditDataScope::Tenant, "a-3"),
        ],
        vec![entitlement("acme:mall"), entitlement("other:mall")],
    );
    assert_eq!(archive.tenant_id, "acme");
    assert_eq!(archive.memberships.len(), 1);
    assert_eq!(archive.memberships[0].user_id, "u-1");
    assert_eq!(archive.instances.len(), 1);
    assert_eq!(archive.instances[0].id, "acme:mall");
    // Only this tenant's tenant-scoped audit rows and its own entitlements.
    assert_eq!(archive.audit.len(), 1);
    assert_eq!(archive.audit[0].id, "a-1");
    assert_eq!(archive.entitlements.len(), 1);
    assert_eq!(archive.entitlements[0].tenant_product_id, "acme:mall");
    assert!(archive.plan.predicate.contains("tenant_id = $1"));
}

fn tenant(id: &str, status: TenantStatus, updated_at: u64) -> TenantRecord {
    TenantRecord {
        id: id.into(),
        name: id.into(),
        status,
        description: None,
        created_at: 0,
        updated_at,
    }
}

#[test]
fn purge_selects_only_pending_tenants_past_the_window() {
    use forge_module_system::tenant_lifecycle::{purge_due, purge_plan};
    let now = 100 * DAY;
    let rows = [
        tenant("active", TenantStatus::Active, 0),
        tenant("fresh", TenantStatus::PendingDeletion, now - 10 * DAY),
        tenant("expired", TenantStatus::PendingDeletion, now - 31 * DAY),
        tenant("suspended", TenantStatus::Suspended, 0),
    ];
    // A pending tenant keeps its retention window based on the last update.
    assert!(!purge_due(&rows[1], now, 30));
    assert!(purge_due(&rows[2], now, 30));
    assert!(!purge_due(&rows[3], now, 30));

    assert_eq!(purge_plan(&rows, now, 30), vec!["expired".to_string()]);
    // Zero retention is rejected: no accidental immediate purge.
    assert!(purge_plan(&rows, now, 0).is_empty());
}
