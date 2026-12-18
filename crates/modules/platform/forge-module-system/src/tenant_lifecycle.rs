//! Tenant lifecycle state machine and data-governance primitives (W7-4).
//!
//! States are explicit so login gating, retention and purge cannot drift apart:
//! a suspended or pending-deletion tenant keeps its rows, loses login, and only
//! becomes purgeable after the retention window.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LifecycleState {
    Active,
    Suspended,
    PendingDeletion { delete_after_unix: u64 },
    Archived,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LifecycleError {
    InvalidTransition,
    InvalidRetention,
}

impl LifecycleError {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InvalidTransition => "lifecycle_invalid_transition",
            Self::InvalidRetention => "lifecycle_invalid_retention",
        }
    }
}

pub fn suspend(state: LifecycleState) -> Result<LifecycleState, LifecycleError> {
    match state {
        LifecycleState::Active => Ok(LifecycleState::Suspended),
        _ => Err(LifecycleError::InvalidTransition),
    }
}

pub fn resume(state: LifecycleState) -> Result<LifecycleState, LifecycleError> {
    match state {
        LifecycleState::Suspended => Ok(LifecycleState::Active),
        _ => Err(LifecycleError::InvalidTransition),
    }
}

pub fn request_delete(
    state: LifecycleState,
    now_unix: u64,
    retention_days: u64,
) -> Result<LifecycleState, LifecycleError> {
    if retention_days == 0 {
        return Err(LifecycleError::InvalidRetention);
    }
    match state {
        LifecycleState::Active | LifecycleState::Suspended => Ok(LifecycleState::PendingDeletion {
            delete_after_unix: now_unix.saturating_add(retention_days.saturating_mul(86_400)),
        }),
        _ => Err(LifecycleError::InvalidTransition),
    }
}

pub fn cancel_delete(state: LifecycleState) -> Result<LifecycleState, LifecycleError> {
    match state {
        LifecycleState::PendingDeletion { .. } => Ok(LifecycleState::Active),
        _ => Err(LifecycleError::InvalidTransition),
    }
}

/// Operator action exposed over HTTP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LifecycleAction {
    Suspend,
    Resume,
    RequestDelete,
    CancelDelete,
}

impl LifecycleAction {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Suspend => "suspend",
            Self::Resume => "resume",
            Self::RequestDelete => "request-delete",
            Self::CancelDelete => "cancel-delete",
        }
    }
}

fn lifecycle_state(status: crate::catalog::TenantStatus) -> LifecycleState {
    match status {
        crate::catalog::TenantStatus::Active => LifecycleState::Active,
        // A disabled tenant behaves like a suspended one for login/purge rules.
        crate::catalog::TenantStatus::Disabled | crate::catalog::TenantStatus::Suspended => {
            LifecycleState::Suspended
        }
        crate::catalog::TenantStatus::PendingDeletion => LifecycleState::PendingDeletion {
            delete_after_unix: 0,
        },
    }
}

fn tenant_status(state: LifecycleState) -> crate::catalog::TenantStatus {
    match state {
        LifecycleState::Active => crate::catalog::TenantStatus::Active,
        LifecycleState::Suspended => crate::catalog::TenantStatus::Suspended,
        LifecycleState::PendingDeletion { .. } => crate::catalog::TenantStatus::PendingDeletion,
        LifecycleState::Archived => crate::catalog::TenantStatus::Disabled,
    }
}

/// Next persisted status for an operator lifecycle action.
pub fn next_status(
    status: crate::catalog::TenantStatus,
    action: LifecycleAction,
    now_unix: u64,
    retention_days: u64,
) -> Result<crate::catalog::TenantStatus, LifecycleError> {
    let state = lifecycle_state(status);
    let next = match action {
        LifecycleAction::Suspend => suspend(state)?,
        LifecycleAction::Resume => resume(state)?,
        LifecycleAction::RequestDelete => request_delete(state, now_unix, retention_days)?,
        LifecycleAction::CancelDelete => cancel_delete(state)?,
    };
    Ok(tenant_status(next))
}

pub fn can_purge(state: LifecycleState, now_unix: u64) -> bool {
    matches!(
        state,
        LifecycleState::PendingDeletion { delete_after_unix } if now_unix >= delete_after_unix
    )
}

/// Only an active tenant may log in; every other state keeps rows but denies
/// access.
pub fn login_allowed(state: LifecycleState) -> bool {
    matches!(state, LifecycleState::Active)
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ExportPlan {
    pub tenant_id: String,
    pub tables: Vec<String>,
    pub predicate: String,
}

/// Tables included in a single-tenant archive.
pub const EXPORT_TABLES: &[&str] = &[
    "forge_tenants",
    "forge_user_tenants",
    "forge_roles",
    "forge_menus",
    "forge_tenant_product_instances",
    "forge_tenant_entitlements",
    "forge_audit",
];

pub fn export_plan(tenant_id: &str) -> ExportPlan {
    ExportPlan {
        tenant_id: tenant_id.to_string(),
        tables: EXPORT_TABLES
            .iter()
            .map(|table| (*table).to_string())
            .collect(),
        // Exports are always filtered; there is no unfiltered dump path.
        predicate: "tenant_id = $1".to_string(),
    }
}

/// Single-tenant archive. Rows belonging to any other tenant are dropped even
/// if a caller passes them in, so an export can never widen by mistake.
#[derive(Debug, Clone)]
pub struct TenantArchive {
    pub tenant_id: String,
    pub plan: ExportPlan,
    pub memberships: Vec<crate::catalog::UserTenantMembership>,
    pub instances: Vec<crate::catalog::TenantProductInstance>,
    /// The tenant's own audit rows (deployment rows never leak in).
    pub audit: Vec<forge_admin_runtime::AuditEntry>,
    /// Entitlement snapshots of the tenant's product instances.
    pub entitlements: Vec<crate::entitlement::EntitlementSnapshot>,
}

pub fn build_archive(
    tenant_id: String,
    memberships: Vec<crate::catalog::UserTenantMembership>,
    instances: Vec<crate::catalog::TenantProductInstance>,
    audit: Vec<forge_admin_runtime::AuditEntry>,
    entitlements: Vec<crate::entitlement::EntitlementSnapshot>,
) -> TenantArchive {
    let plan = export_plan(&tenant_id);
    let memberships = memberships
        .into_iter()
        .filter(|row| row.tenant_id.as_deref() == Some(tenant_id.as_str()))
        .collect();
    let instances: Vec<crate::catalog::TenantProductInstance> = instances
        .into_iter()
        .filter(|row| row.tenant_id == tenant_id)
        .collect();
    let instance_ids: std::collections::BTreeSet<&str> =
        instances.iter().map(|row| row.id.as_str()).collect();
    let audit = audit
        .into_iter()
        .filter(|entry| {
            entry.tenant_id.as_deref() == Some(tenant_id.as_str())
                && entry.data_scope == forge_admin_runtime::AuditDataScope::Tenant
        })
        .collect();
    let entitlements = entitlements
        .into_iter()
        .filter(|row| instance_ids.contains(row.tenant_product_id.as_str()))
        .collect();
    TenantArchive {
        tenant_id,
        plan,
        memberships,
        instances,
        audit,
        entitlements,
    }
}

/// A pending-deletion tenant becomes purgeable once its retention window (from
/// the last update) has elapsed. Active/suspended tenants are never candidates.
pub fn purge_due(
    tenant: &crate::catalog::TenantRecord,
    now_unix: u64,
    retention_days: u64,
) -> bool {
    if retention_days == 0 || tenant.status != crate::catalog::TenantStatus::PendingDeletion {
        return false;
    }
    now_unix
        >= tenant
            .updated_at
            .saturating_add(retention_days.saturating_mul(86_400))
}

/// Tenant ids a retention job may purge, in a stable order.
pub fn purge_plan(
    tenants: &[crate::catalog::TenantRecord],
    now_unix: u64,
    retention_days: u64,
) -> Vec<String> {
    let mut ids: Vec<String> = tenants
        .iter()
        .filter(|tenant| purge_due(tenant, now_unix, retention_days))
        .map(|tenant| tenant.id.clone())
        .collect();
    ids.sort();
    ids
}
